//! What a model's tokens would cost at its API prices, for the ledger (ledger.rs): what a
//! subscription's work would have cost, and what an account that pays by the token did cost.
//!
//! The prices are `prices.json`, which scripts/prices.mjs writes from LiteLLM's list (the
//! Anthropic, OpenAI and Google Gemini chat models, in dollars per million tokens), with `[prices]`
//! in config.toml over them for a model the list doesn't have yet or has wrong. A model neither
//! has is unpriced: the ledger keeps its tokens and says so, never counting them as free.
//!
//! How a call is priced (Anthropic's pricing and LiteLLM's fields): cache writes kept for an
//! hour cost more than five-minute ones; a prompt over a model's threshold (`above`, Claude
//! Haiku 5.5's 100,000 tokens, OpenAI's 272,000) moves the whole call to the higher prices;
//! Claude's fast mode is a multiple of every price (`fast`), OpenAI's priority and Ultrafast tiers
//! prices of their own (`priority`, `ultrafast`); a web search is a price per search.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

/// One price list, in dollars per million tokens. Every field is optional so that config.toml
/// can give just the ones it changes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PriceRates"))]
pub struct Rates {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read: Option<f64>,
    /// A cache write kept five minutes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write: Option<f64>,
    /// A cache write kept an hour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_1h: Option<f64>,
}

/// A prompt size above which a model's calls cost more, and what they cost then.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "PriceAbove"))]
pub struct Above {
    pub tokens: u64,
    #[serde(flatten)]
    pub rates: Rates,
    /// What they cost then in OpenAI's priority tier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Rates>,
    /// What they cost then in OpenAI's Ultrafast tier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ultrafast: Option<Rates>,
}

/// A model's prices: `prices.json`'s entry, or `[prices."<model>"]` in config.toml.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct Price {
    #[serde(flatten)]
    pub rates: Rates,
    /// Dollars per web search.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub above: Option<Above>,
    /// OpenAI's priority tier, which Codex's fast mode runs on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Rates>,
    /// OpenAI's Ultrafast tier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ultrafast: Option<Rates>,
    /// Claude's fast mode: every price times this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fast: Option<f64>,
    /// Its context window, in tokens: what a session's context meter fills.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<u64>,
}

#[derive(Deserialize)]
struct Bundled {
    models: BTreeMap<String, Price>,
}

fn bundled() -> &'static BTreeMap<String, Price> {
    static LIST: OnceLock<BTreeMap<String, Price>> = OnceLock::new();
    LIST.get_or_init(|| serde_json::from_str::<Bundled>(include_str!("prices.json")).map(|b| b.models).unwrap_or_default())
}

/// The speed tier a model call ran on: standard, fast (Claude's fast mode, OpenAI's priority
/// tier), or OpenAI's Ultrafast tier.
///
/// Stored in the ledger's `calls.fast` column as `0`, `1`, `2` (`code`, `from_code`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    #[default]
    Standard = 0,
    Fast = 1,
    Ultrafast = 2,
}

impl Tier {
    /// The integer stored in `calls.fast`: `0` standard, `1` fast, `2` ultrafast.
    pub const fn code(self) -> i64 {
        self as i64
    }

    /// Decodes an integer from `calls.fast`. Unknown positive values fall back to `Fast`,
    /// matching how an older build (`fast != 0`) reads a tier it doesn't know yet.
    pub const fn from_code(n: i64) -> Self {
        match n {
            ..=0 => Self::Standard,
            2 => Self::Ultrafast,
            _ => Self::Fast,
        }
    }

    /// Parses a persisted tier name, returning `None` for an unknown future name.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "standard" => Some(Self::Standard),
            "fast" => Some(Self::Fast),
            "ultrafast" => Some(Self::Ultrafast),
            _ => None,
        }
    }
}

/// What one call used, as far as its price goes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Used {
    pub input: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub cache_write_1h: u64,
    pub output: u64,
    pub searches: u64,
    /// The biggest prompt among the calls summed here, against the model's `above`.
    pub prompt: u64,
    pub tier: Tier,
}

/// The names a model is looked up by, in order: as written, without a context size in
/// brackets (`fable[1m]`), a provider before a slash (`anthropic/…`, `gemini/…`), a version
/// after an `@` (Vertex's), a date at the end (`-20251001`), or a reasoning effort level at the
/// end (`gemini-4-neon-high`, as Antigravity names them), with the `-tiered` some of its records
/// have before that (`gemini-4-hydrogen-tiered-high`, 2026-12-22), a name no price list has: the
/// model it's named for is the nearest one with a price.
fn names(model: &str) -> Vec<String> {
    let mut out = vec![model.to_string()];
    let mut m = model.split('[').next().unwrap_or(model).trim().to_string();
    if let Some((_, rest)) = m.rsplit_once('/') {
        m = rest.to_string();
    }
    if let Some((base, _)) = m.split_once('@') {
        m = base.to_string();
    }
    out.push(m.clone());
    if let Some((base, date)) = m.rsplit_once('-') {
        if date.len() == 8 && date.chars().all(|c| c.is_ascii_digit()) {
            m = base.to_string();
            out.push(m.clone());
        }
    }
    for effort in ["-minimal", "-low", "-medium", "-high", "-xhigh"] {
        if let Some(base) = m.strip_suffix(effort) {
            if !base.is_empty() {
                out.push(base.to_string());
            }
            if let Some(model) = base.strip_suffix("-tiered").filter(|m| !m.is_empty()) {
                out.push(model.to_string());
            }
            break;
        }
    }
    out.dedup();
    out
}

/// Every prompt size some model's prices change above, the bundled list's and config.toml's,
/// smallest first: a report sums calls by which of these their prompts passed (ledger.rs).
pub fn thresholds(overrides: &BTreeMap<String, Price>) -> Vec<u64> {
    let mut out: Vec<u64> = bundled().values().chain(overrides.values()).filter_map(|p| p.above.as_ref().map(|a| a.tokens)).filter(|t| *t > 0).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// A model's prices: config.toml's over the bundled list's, each found by the first of the
/// model's names it has, so `[prices."claude-haiku-4-5"]` covers `claude-haiku-4-5-20251001`
/// though the list has that one under its own name, and a field config.toml leaves out is the
/// list's.
pub fn price_of(model: &str, overrides: &BTreeMap<String, Price>) -> Option<Price> {
    let names = names(model);
    let base = names.iter().find_map(|n| bundled().get(n));
    let mine = names.iter().find_map(|n| overrides.get(n));
    match (base, mine) {
        (None, None) => None,
        (Some(b), None) => Some(b.clone()),
        (base, Some(m)) => Some(over(base.cloned().unwrap_or_default(), m)),
    }
}

fn over(base: Price, mine: &Price) -> Price {
    let rates = |b: &Rates, m: &Rates| Rates {
        input: m.input.or(b.input),
        output: m.output.or(b.output),
        cache_read: m.cache_read.or(b.cache_read),
        cache_write: m.cache_write.or(b.cache_write),
        cache_write_1h: m.cache_write_1h.or(b.cache_write_1h),
    };
    // A table both have is merged rate by rate too, so a priority input price alone keeps the
    // list's priority output; a long-prompt tier only where it's the same tier.
    let table = |b: Option<Rates>, m: Option<&Rates>| match (b, m) {
        (Some(b), Some(m)) => Some(rates(&b, m)),
        (b, m) => m.cloned().or(b),
    };
    let above = match (base.above, &mine.above) {
        (Some(b), Some(m)) if b.tokens == m.tokens => Some(Above {
            tokens: m.tokens,
            rates: rates(&b.rates, &m.rates),
            priority: table(b.priority, m.priority.as_ref()),
            ultrafast: table(b.ultrafast, m.ultrafast.as_ref()),
        }),
        (b, m) => m.clone().or(b),
    };
    Price {
        rates: rates(&base.rates, &mine.rates),
        search: mine.search.or(base.search),
        above,
        priority: table(base.priority, mine.priority.as_ref()),
        ultrafast: table(base.ultrafast, mine.ultrafast.as_ref()),
        fast: mine.fast.or(base.fast),
        context: mine.context.or(base.context),
    }
}

/// A model's context window in tokens: a million for one named with `[1m]` (Claude Code's
/// 1M-context variant), else `context` in config.toml's `[prices."<model>"]` over the bundled
/// list's, so a model the list doesn't have yet gets its meter's limit there, and none for a
/// model neither knows.
pub fn context_window(model: &str) -> Option<u64> {
    crate::config::with_prices(|mine| window_with(model, mine))
}

fn window_with(model: &str, overrides: &BTreeMap<String, Price>) -> Option<u64> {
    if model.contains("[1m]") {
        return Some(1_000_000);
    }
    price_of(model, overrides).and_then(|p| p.context)
}

/// What `used` costs at `price`, in dollars, or none when the price lacks input or output.
/// A cache price it lacks is taken as the input price, which errs on the high side; an hour's
/// cache write it lacks, as a five-minute one.
pub fn cost(price: &Price, used: &Used) -> Option<f64> {
    let with = |base: &Rates, top: &Rates| over(Price { rates: base.clone(), ..Default::default() }, &Price { rates: top.clone(), ..Default::default() }).rates;
    let long = price.above.as_ref().filter(|a| a.tokens > 0 && used.prompt > a.tokens);
    let mut r = match long {
        Some(a) => with(&price.rates, &a.rates),
        None => price.rates.clone(),
    };
    let mut times = 1.0;
    match used.tier {
        Tier::Standard => {}
        Tier::Fast => {
            let fast = match long {
                Some(a) => a.priority.as_ref(),
                None => price.priority.as_ref(),
            };
            match (fast, &price.priority, price.fast) {
                (Some(p), _, _) => r = with(&r, p),
                // A long prompt where only a short one's priority prices are listed: the long prices,
                // as older models bill a long prompt in priority (GPT-5.4).
                (None, Some(_), _) => {}
                (None, None, Some(f)) => times = f,
                (None, None, None) => {}
            }
        }
        Tier::Ultrafast => {
            let ultrafast = match long {
                Some(a) => a.ultrafast.as_ref(),
                None => price.ultrafast.as_ref(),
            };
            // A model or prompt length with no Ultrafast rate listed falls back to the standard
            // (or long-prompt standard) rates, matching how a fast call with no fast rate behaves.
            if let Some(u) = ultrafast {
                r = with(&r, u);
            }
        }
    }
    let input = r.input?;
    let output = r.output?;
    let cache_read = r.cache_read.unwrap_or(input);
    let cache_write = r.cache_write.unwrap_or(input);
    let cache_write_1h = r.cache_write_1h.unwrap_or(cache_write);
    let per_million = used.input as f64 * input
        + used.cache_read as f64 * cache_read
        + used.cache_write as f64 * cache_write
        + used.cache_write_1h as f64 * cache_write_1h
        + used.output as f64 * output;
    Some(per_million / 1e6 * times + used.searches as f64 * price.search.unwrap_or(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn used(input: u64, cache_read: u64, cache_write: u64, cache_write_1h: u64, output: u64) -> Used {
        Used { input, cache_read, cache_write, cache_write_1h, output, prompt: input + cache_read + cache_write + cache_write_1h, ..Default::default() }
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn the_bundled_list_reads_and_has_the_models_sessions_use() {
        // GPT-6.3 Astra ran unpriced for a day (2026-12-11) after Codex's override moved to it, and
        // Claude Opus 5.6 for most of one (2026-12-21) after Claude Code's `opus` did.
        for m in ["claude-opus-5-6", "claude-opus-5-5", "claude-fable-5-1", "claude-fable-5-2", "claude-sonnet-5-6", "claude-sonnet-5-5", "claude-haiku-5-5", "gpt-6-astra", "gpt-6.2-astra", "gpt-6.3-astra", "gemini-4-neon", "gemini-4-carbon", "gemini-4-argon", "gemini-3.8-flash"] {
            assert!(bundled().contains_key(m), "{m} isn't in prices.json");
        }
        // OpenAI's Ultrafast tier: listed on these four models, short and long, and not on GPT-6.3 Astra.
        for m in ["gpt-6-astra", "gpt-6.1-sol", "gpt-6.2-astra", "gpt-6.2-sol"] {
            let p = &bundled()[m];
            assert!(p.ultrafast.is_some(), "{m} should have ultrafast rates");
            assert!(p.above.as_ref().and_then(|a| a.ultrafast.as_ref()).is_some(), "{m} should have long-prompt ultrafast rates");
        }
        let astra63 = &bundled()["gpt-6.3-astra"];
        assert_eq!(astra63.ultrafast, None);
        assert_eq!(astra63.above.as_ref().and_then(|a| a.ultrafast.as_ref()), None);
    }

    #[test]
    fn gemini_models_and_effort_suffixes_are_priced() {
        let none = BTreeMap::new();
        // Gemini 4 Neon: $3 in, $15 out, $0.15 cache reads, 1M context.
        let p = price_of("gemini-4-neon-high", &none).unwrap();
        assert_eq!(p, price_of("gemini-4-neon", &none).unwrap());
        assert_eq!(price_of("gemini/gemini-4-neon", &none).unwrap(), p);
        let c = cost(&p, &used(1_000_000, 1_000_000, 0, 0, 1_000_000)).unwrap();
        assert!(near(c, 3.0 + 0.15 + 15.0), "{c}");
        assert_eq!(context_window("gemini-4-neon-high"), Some(1_048_576));
        for (with_effort, base) in [
            ("gemini-4-neon-xhigh", "gemini-4-neon"),
            ("gemini-4-carbon-medium", "gemini-4-carbon"),
            ("gemini-3.8-flash-low", "gemini-3.8-flash"),
            ("claude-opus-5-5-high", "claude-opus-5-5"),
            ("gemini-4-hydrogen-tiered-high", "gemini-4-hydrogen"),
        ] {
            assert!(price_of(base, &none).is_some(), "{base}");
            assert_eq!(price_of(with_effort, &none), price_of(base, &none), "{with_effort}");
        }
        // A config override for one effort level still wins over the base model's bundled price.
        let mut mine = BTreeMap::new();
        mine.insert("gemini-4-neon-high".to_string(), Price { rates: Rates { input: Some(9.0), ..Default::default() }, ..Default::default() });
        let custom = price_of("gemini-4-neon-high", &mine).unwrap();
        assert_eq!((custom.rates.input, custom.rates.output), (Some(9.0), Some(15.0)));
    }

    #[test]
    fn claude_prices_each_kind_of_token_and_an_hours_cache_write_above_a_five_minute_one() {
        // Claude Opus 5.5: $4 in, $20 out, $0.20 cache reads, $5 and $8 cache writes.
        let p = price_of("claude-opus-5-5", &BTreeMap::new()).unwrap();
        let c = cost(&p, &used(1_000_000, 1_000_000, 1_000_000, 1_000_000, 1_000_000)).unwrap();
        assert!(near(c, 4.0 + 0.2 + 5.0 + 8.0 + 20.0), "{c}");
    }

    #[test]
    fn agrees_with_what_claude_code_says_its_sessions_cost() {
        // Two sessions' `lastModelUsage` in Claude Code 2.1.296's .claude.json, cache writes all
        // kept an hour as its sessions write them, and the `costUSD` it worked out.
        let opus = price_of("claude-opus-5-5", &BTreeMap::new()).unwrap();
        let c = cost(&opus, &used(3200, 141_688_446, 0, 632_601, 303_531)).unwrap();
        assert!((c - 39.4819172).abs() < 1e-6, "{c}");
        let fable = price_of("claude-fable-5-1", &BTreeMap::new()).unwrap();
        let c = cost(&fable, &used(8346, 52_442_476, 0, 2_186_741, 184_039)).unwrap();
        assert!((c - 66.130849).abs() < 1e-6, "{c}");
    }

    #[test]
    fn fast_mode_multiplies_every_claude_price() {
        let p = price_of("claude-opus-5-5", &BTreeMap::new()).unwrap();
        let fast = cost(&p, &Used { tier: Tier::Fast, ..used(1_000_000, 0, 0, 0, 1_000_000) }).unwrap();
        assert!(near(fast, 2.0 * 24.0), "{fast}");
    }

    /// A model whose fast mode has gone keeps its multiple for the turns that ran fast, which
    /// their transcripts record as fast: Opus 4.8's was $10 in and $50 out a million at launch.
    #[test]
    fn a_turn_that_ran_fast_on_a_model_whose_fast_mode_has_gone_keeps_its_price() {
        let p = price_of("claude-opus-4-8", &BTreeMap::new()).unwrap();
        let fast = cost(&p, &Used { tier: Tier::Fast, ..used(1_000_000, 0, 0, 0, 1_000_000) }).unwrap();
        assert!(near(fast, 10.0 + 50.0), "{fast}");
        let standard = cost(&p, &used(1_000_000, 0, 0, 0, 1_000_000)).unwrap();
        assert!(near(standard, 5.0 + 25.0), "{standard}");
    }

    #[test]
    fn a_prompt_over_the_threshold_moves_the_whole_call_to_the_higher_prices() {
        let p = price_of("claude-haiku-5-5", &BTreeMap::new()).unwrap();
        let small = cost(&p, &used(100_000, 0, 0, 0, 0)).unwrap();
        let big = cost(&p, &used(100_001, 0, 0, 0, 0)).unwrap();
        assert!(near(small, 0.01), "{small}");
        assert!(near(big, 100_001.0 * 0.5 / 1e6), "{big}");
    }

    #[test]
    fn openai_fast_mode_is_its_priority_tier() {
        let p = price_of("gpt-6-astra", &BTreeMap::new()).unwrap();
        let fast = cost(&p, &Used { tier: Tier::Fast, ..used(0, 0, 0, 0, 1_000_000) }).unwrap();
        assert!(near(fast, p.priority.as_ref().unwrap().output.unwrap()), "{fast}");
    }

    #[test]
    fn a_long_prompt_in_fast_mode_has_its_own_prices() {
        // GPT-5.6 Sol over 272,000 tokens in priority: $20 in, $90 out a million (OpenAI's
        // fast-mode pricing).
        let p = price_of("gpt-5.6-sol", &BTreeMap::new()).unwrap();
        let c = cost(&p, &Used { tier: Tier::Fast, ..used(300_000, 0, 0, 0, 1_000) }).unwrap();
        assert!(near(c, 0.3 * 20.0 + 0.001 * 90.0), "{c}");
        // Without long-prompt priority prices listed, the long prompt's own prices.
        let mut short_only = p.clone();
        short_only.above.as_mut().unwrap().priority = None;
        let c = cost(&short_only, &Used { tier: Tier::Fast, ..used(300_000, 0, 0, 0, 0) }).unwrap();
        assert!(near(c, 0.3 * 10.0), "{c}");
    }

    #[test]
    fn openai_ultrafast_tier_prices_each_supported_model_under_and_over_the_long_prompt_line() {
        let none = BTreeMap::new();
        // OpenAI's pricing page: gpt-6.2-astra & gpt-6.2-sol at 3x Standard (promo to 2027-02-28),
        // gpt-6-astra & gpt-6.1-sol at 6x Standard, under and over 272k prompt tokens.
        for (model, short_rates, long_rates) in [
            ("gpt-6.2-astra", (24.0, 1.2, 30.0, 120.0), (48.0, 2.4, 60.0, 180.0)),
            ("gpt-6.2-sol", (6.0, 0.3, 7.5, 30.0), (12.0, 0.6, 15.0, 45.0)),
            ("gpt-6-astra", (60.0, 6.0, 75.0, 300.0), (120.0, 12.0, 150.0, 450.0)),
            ("gpt-6.1-sol", (12.0, 0.6, 15.0, 60.0), (24.0, 1.2, 30.0, 90.0)),
        ] {
            let p = price_of(model, &none).unwrap();
            // Short prompt (prompt = 200k <= 272k): 50k each of input, cache_read, cache_write + 10k output.
            let short = Used { tier: Tier::Ultrafast, ..used(50_000, 50_000, 50_000, 0, 10_000) };
            let expected_short = (50_000.0 * (short_rates.0 + short_rates.1 + short_rates.2) + 10_000.0 * short_rates.3) / 1e6;
            let got_short = cost(&p, &short).unwrap();
            assert!(near(got_short, expected_short), "{model} short: {got_short} != {expected_short}");
            // Long prompt (prompt = 300k > 272k): 100k each of input, cache_read, cache_write + 10k output.
            let long = Used { tier: Tier::Ultrafast, ..used(100_000, 100_000, 100_000, 0, 10_000) };
            let expected_long = (100_000.0 * (long_rates.0 + long_rates.1 + long_rates.2) + 10_000.0 * long_rates.3) / 1e6;
            let got_long = cost(&p, &long).unwrap();
            assert!(near(got_long, expected_long), "{model} long: {got_long} != {expected_long}");
        }
    }

    #[test]
    fn ultrafast_without_rates_falls_back_to_standard_like_fast_without_fast_rates() {
        let none = BTreeMap::new();
        // GPT-6.3 Astra has priority rates but no Ultrafast tier: Ultrafast falls back to Standard
        // (and long-prompt Standard above 272k), matching how Fast falls back on a model with no
        // fast/priority rates (like gpt-6-cyber).
        let astra63 = price_of("gpt-6.3-astra", &none).unwrap();
        let short_std = cost(&astra63, &used(100_000, 0, 0, 0, 10_000)).unwrap();
        let short_uf = cost(&astra63, &Used { tier: Tier::Ultrafast, ..used(100_000, 0, 0, 0, 10_000) }).unwrap();
        assert!(near(short_uf, short_std), "{short_uf} != {short_std}");
        let long_std = cost(&astra63, &used(300_000, 0, 0, 0, 10_000)).unwrap();
        let long_uf = cost(&astra63, &Used { tier: Tier::Ultrafast, ..used(300_000, 0, 0, 0, 10_000) }).unwrap();
        assert!(near(long_uf, long_std), "{long_uf} != {long_std}");

        // Parallel check for Fast on a model with neither priority nor fast multiplier.
        let cyber = price_of("gpt-6-cyber", &none).unwrap();
        assert_eq!(cost(&cyber, &Used { tier: Tier::Fast, ..used(100_000, 0, 0, 0, 10_000) }), cost(&cyber, &used(100_000, 0, 0, 0, 10_000)));

        // Short-only ultrafast on a long prompt falls back to long-prompt standard rates.
        let mut short_only = price_of("gpt-6.2-astra", &none).unwrap();
        short_only.above.as_mut().unwrap().ultrafast = None;
        let long_fallback = cost(&short_only, &Used { tier: Tier::Ultrafast, ..used(300_000, 0, 0, 0, 0) }).unwrap();
        assert!(near(long_fallback, 0.3 * 16.0), "{long_fallback}");

        // A config.toml override can supply Ultrafast rates for a model without bundled ones.
        let mut mine = BTreeMap::new();
        let rates = |input: f64, output: f64| Rates { input: Some(input), output: Some(output), ..Default::default() };
        mine.insert(
            "gpt-6.3-astra".to_string(),
            Price {
                ultrafast: Some(rates(48.0, 240.0)),
                above: Some(Above { tokens: 272_000, ultrafast: Some(rates(96.0, 360.0)), ..Default::default() }),
                ..Default::default()
            },
        );
        let custom = price_of("gpt-6.3-astra", &mine).unwrap();
        assert!(near(cost(&custom, &Used { tier: Tier::Ultrafast, ..used(100_000, 0, 0, 0, 10_000) }).unwrap(), 0.1 * 48.0 + 0.01 * 240.0));
        assert!(near(cost(&custom, &Used { tier: Tier::Ultrafast, ..used(300_000, 0, 0, 0, 10_000) }).unwrap(), 0.3 * 96.0 + 0.01 * 360.0));
    }

    #[test]
    fn tier_codes_round_trip_and_unknown_positive_codes_fall_back_to_fast() {
        assert_eq!((Tier::Standard.code(), Tier::Fast.code(), Tier::Ultrafast.code()), (0, 1, 2));
        assert_eq!(Tier::from_code(0), Tier::Standard);
        assert_eq!(Tier::from_code(1), Tier::Fast);
        assert_eq!(Tier::from_code(2), Tier::Ultrafast);
        assert_eq!(Tier::from_code(3), Tier::Fast);
        assert_eq!(Tier::from_code(-1), Tier::Standard);
        assert_eq!(Tier::from_name("ultrafast"), Some(Tier::Ultrafast));
        assert_eq!(Tier::from_name("fast"), Some(Tier::Fast));
        assert_eq!(Tier::from_name("standard"), Some(Tier::Standard));
        assert_eq!(Tier::from_name("future"), None);
    }

    #[test]
    fn knows_each_models_context_window() {
        assert_eq!(context_window("claude-opus-5-5"), Some(1_000_000));
        assert_eq!(context_window("claude-haiku-4-5-20251001"), Some(200_000));
        assert_eq!(context_window("claude-sonnet-4-5[1m]"), Some(1_000_000));
        assert_eq!(context_window("gpt-0-unknown"), None);
    }

    #[test]
    fn config_tomls_context_window_goes_over_the_lists() {
        let mut mine = BTreeMap::new();
        mine.insert("claude-new-6".to_string(), Price { context: Some(1_000_000), ..Default::default() });
        mine.insert("claude-haiku-4-5".to_string(), Price { context: Some(400_000), ..Default::default() });
        assert_eq!(window_with("claude-new-6-20270101", &mine), Some(1_000_000));
        assert_eq!(window_with("claude-haiku-4-5-20251001", &mine), Some(400_000));
        assert_eq!(window_with("claude-haiku-4-5[1m]", &mine), Some(1_000_000));
        assert_eq!(window_with("claude-new-7", &mine), None);
    }

    #[test]
    fn config_tomls_prices_go_over_the_lists_field_by_field_whatever_name_finds_each() {
        let mut mine = BTreeMap::new();
        mine.insert("anthropic/claude-fable-5-2".to_string(), Price { rates: Rates { input: Some(9.0), ..Default::default() }, ..Default::default() });
        let p = price_of("anthropic/claude-fable-5-2", &mine).unwrap();
        assert_eq!((p.rates.input, p.rates.output, p.context), (Some(9.0), Some(40.0), Some(1_000_000)));
        let mut mine = BTreeMap::new();
        mine.insert("claude-haiku-4-5".to_string(), Price { rates: Rates { output: Some(6.0), ..Default::default() }, ..Default::default() });
        let p = price_of("claude-haiku-4-5-20251001", &mine).unwrap();
        assert_eq!((p.rates.input, p.rates.output), (Some(1.0), Some(6.0)));
    }

    #[test]
    fn config_tomls_priority_and_long_prompt_prices_go_over_the_lists_rate_by_rate() {
        let listed = price_of("gpt-6.2-sol", &BTreeMap::new()).unwrap();
        let input = |v: f64| Rates { input: Some(v), ..Default::default() };
        let mut mine = BTreeMap::new();
        let above = Above { tokens: 272_000, rates: input(5.0), priority: Some(input(9.0)), ultrafast: Some(input(14.0)) };
        mine.insert("openai/gpt-6.2-sol".to_string(), Price { priority: Some(input(5.0)), ultrafast: Some(input(7.0)), above: Some(above), ..Default::default() });
        let p = price_of("openai/gpt-6.2-sol", &mine).unwrap();
        let (priority, ultrafast, long) = (p.priority.unwrap(), p.ultrafast.unwrap(), p.above.unwrap());
        assert_eq!((priority.input, priority.output), (Some(5.0), listed.priority.unwrap().output));
        assert_eq!((ultrafast.input, ultrafast.output), (Some(7.0), listed.ultrafast.unwrap().output));
        let listed_long = listed.above.unwrap();
        assert_eq!((long.rates.input, long.rates.output), (Some(5.0), listed_long.rates.output));
        assert_eq!((long.priority.as_ref().unwrap().input, long.priority.as_ref().unwrap().output), (Some(9.0), listed_long.priority.unwrap().output));
        assert_eq!((long.ultrafast.as_ref().unwrap().input, long.ultrafast.as_ref().unwrap().output), (Some(14.0), listed_long.ultrafast.unwrap().output));
        // Another tier is config.toml's alone.
        mine.insert("openai/gpt-6.2-sol".to_string(), Price { above: Some(Above { tokens: 128_000, rates: input(5.0), priority: None, ultrafast: None }), ..Default::default() });
        let long = price_of("openai/gpt-6.2-sol", &mine).unwrap().above.unwrap();
        assert_eq!((long.tokens, long.rates.output, long.priority, long.ultrafast), (128_000, None, None, None));
    }

    #[test]
    fn thresholds_take_in_config_tomls() {
        let mut mine = BTreeMap::new();
        mine.insert("x".to_string(), Price { above: Some(Above { tokens: 64_000, ..Default::default() }), ..Default::default() });
        let t = thresholds(&mine);
        assert!(t.contains(&64_000) && t.contains(&272_000) && t.contains(&100_000), "{t:?}");
        assert!(t.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn names_are_found_without_a_context_size_a_provider_or_a_date() {
        let none = BTreeMap::new();
        assert!(price_of("claude-opus-5-5[1m]", &none).is_some());
        assert!(price_of("anthropic/claude-opus-5-5", &none).is_some());
        assert_eq!(price_of("claude-haiku-4-5-20991231", &none), price_of("claude-haiku-4-5", &none));
        assert!(price_of("gpt-0-unknown", &none).is_none());
    }

    #[test]
    fn config_prices_fill_in_a_model_and_change_one_field_of_another() {
        let mut mine = BTreeMap::new();
        mine.insert("my-own-model".to_string(), Price { rates: Rates { input: Some(1.0), output: Some(2.0), ..Default::default() }, ..Default::default() });
        mine.insert("claude-opus-5-5".to_string(), Price { rates: Rates { output: Some(30.0), ..Default::default() }, ..Default::default() });
        let review = price_of("my-own-model", &mine).unwrap();
        // No cache price given: cache reads cost what input does.
        assert!(near(cost(&review, &used(0, 1_000_000, 0, 0, 1_000_000)).unwrap(), 3.0));
        let opus = price_of("claude-opus-5-5", &mine).unwrap();
        assert_eq!((opus.rates.input, opus.rates.output), (Some(4.0), Some(30.0)));
    }
}
