//! What each harness can do, as a manifest the windows are given (wiretypes.rs writes it into
//! `src/wire/harness.ts`, from which `src/harness.ts` derives its lists and labels): one
//! `HarnessCaps` an adapter, in `ADAPTERS`' order, each read off the adapter's own answers, so
//! the windows never keep a second copy of what an adapter says. The answers that aren't a yes
//! or no have their types here (`RenameSupport`, `DrawsOn`).

use super::{adapters, Adapter};

/// Whether a harness supports renaming sessions where it keeps names (`Adapter::rename`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenameSupport {
    None,
    LiveOnly,
    All,
}

/// Which OS platforms a harness supports image drawing on (`Pictures::draw`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawsOn {
    None,
    MacOnly,
    All,
}

impl DrawsOn {
    /// Whether a harness with this capability draws session emblems on this OS.
    pub fn here(self) -> bool {
        match self {
            DrawsOn::All => true,
            DrawsOn::MacOnly => crate::os::is_macos(),
            DrawsOn::None => false,
        }
    }
}

impl dyn Adapter {
    /// Whether this adapter's accounts draw pictures (`Pictures::draw`) on this OS. Non-overridable
    /// and derived directly from `Pictures::draws_on` so the engine and generated `HARNESS_CAPS`
    /// stay in step.
    pub fn draws(&self) -> bool {
        self.pictures().is_some_and(|p| p.draws_on().here())
    }
}

/// Static capability manifest for one harness, exported to `src/wire/harness.ts`
/// so `src/harness.ts` derives every list and label from `ADAPTERS` rather than hand-copying them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HarnessCaps {
    pub id: &'static str,
    pub word: &'static str,
    pub app: &'static str,
    pub account: bool,
    pub rename: RenameSupport,
    pub name_kept: &'static str,
    pub moves_accounts: bool,
    pub moves_folders: bool,
    pub fresh_side: bool,
    pub draws: DrawsOn,
    pub edits: bool,
    pub takes_between_steps: bool,
    /// Its accounts can be signed in from another device (`Adapter::remote_sign_in`).
    pub signs_in_elsewhere: bool,
    /// Delete can remove its sessions for good (`Adapter::deletes`).
    pub deletes: bool,
    /// Effort levels its command line and adapter take, lowest first (`Adapter::efforts`).
    pub efforts: &'static [(&'static str, &'static str)],
}

/// Static capability table for every registered harness, in UI display order (`ADAPTERS`).
pub fn caps() -> Vec<HarnessCaps> {
    adapters()
        .iter()
        .map(|a| HarnessCaps {
            id: a.harness().config(),
            word: a.harness().word(),
            app: a.app_label(),
            account: a.is_account(),
            rename: a.rename_support(),
            name_kept: a.name_kept(),
            moves_accounts: a.moves_accounts().is_some(),
            moves_folders: a.moves_folders().is_some(),
            fresh_side: a.supports_fresh_side(),
            draws: a.pictures().map_or(DrawsOn::None, |p| p.draws_on()),
            edits: a.supports_edit_from(),
            takes_between_steps: a.takes_between_steps(),
            signs_in_elsewhere: a.remote_sign_in().is_some(),
            deletes: a.deletes(),
            efforts: a.efforts(),
        })
        .collect()
}
