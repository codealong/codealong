//! The engine's answers to what acp asks of it (acp/slot.rs `Above`), from the harnesses'
//! adapters, the bots, and the readers of Codealong's own messages, which acp can't name. They're
//! filled into acp's slot here, the one place outside tests that does (src/conventions.test.ts
//! holds it so).

use std::path::Path;

use crate::acp::slot::Above;
use crate::config::{AccountCfg, Config};
use crate::glance::Glance;
use crate::harness::{self, Acp};
use crate::model::{Harness, SessionMode};
use crate::start::Place;
use codealong_model::bots::BotTools;

struct Answers;

crate::fill_acp_slot!(Answers);

impl Above for Answers {
    fn acp(&self, h: Harness) -> Option<&'static dyn Acp> {
        harness::adapter(h).acp()
    }

    fn acps(&self) -> Vec<&'static dyn Acp> {
        harness::all().filter_map(|a| a.acp()).collect()
    }

    fn picks_effort(&self, h: Harness) -> bool {
        !harness::adapter(h).efforts().is_empty()
    }

    fn mode(&self, h: Harness, id: &str) -> Option<SessionMode> {
        harness::adapter(h).mode(id)
    }

    fn asks_aside(&self, h: Harness) -> bool {
        harness::adapter(h).asks_aside().is_some()
    }

    fn places(&self, account: &AccountCfg, home: &Path) -> Option<Vec<Place>> {
        harness::of(account).and_then(|a| a.places(account, home).ok())
    }

    fn accounts_of(&self, cfg: &Config, h: Harness) -> Vec<AccountCfg> {
        harness::accounts_of(cfg, h)
    }

    fn bot_tools(&self, key: &str) -> Option<BotTools> {
        crate::bots::tools::tools_for(key)
    }

    fn glance(&self, text: &str) -> Glance {
        crate::glance::of_single(text)
    }

    fn is_held_notice(&self, text: &str) -> bool {
        crate::autoreview::is_held_notice(text)
    }

    fn review_ref(&self, text: &str) -> Option<(String, String)> {
        crate::autoreview::review_ref(text)
    }

    fn by_codealong(&self, text: &str) -> String {
        crate::glance::by_codealong(text)
    }
}
