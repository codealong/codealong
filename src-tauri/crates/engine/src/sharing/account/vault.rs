//! Explicit local backup through 1Password CLI 2. Never run on sync or identity
//! lookup. The recovery code crosses only the child's pipes. Even JSON errors
//! can contain field values, so no CLI output or parser diagnostics reach IPC.
use std::{collections::BTreeMap, ffi::OsString, path::Path, sync::Mutex, time::Duration};
use anyhow::{anyhow, bail, ensure, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use crate::{os, procs};
use super::{Keys, PersonStatus};

const TAG: &str = "Codealong/identity-v1";
const TITLE: &str = "Codealong recovery · ";
const INSTALL: &str = "Install 1Password CLI 2.30 or later in its standard location and try again.";

fn setup() -> anyhow::Error {
    let help = "Open 1Password, sign in and enable “Integrate with 1Password CLI” in Settings › Developer. Approve the request and try again.";
    if os::is_macos() {
        return anyhow!("{help} If macOS blocked access, check “Data shared by 1Password” for the requesting app in System Settings › Privacy & Security › Files & Folders.");
    }
    anyhow!(help)
}
const INVALID: &str = "The 1Password backup doesn’t match this person ID. Check the item in 1Password.";
static BUSY: Mutex<()> = Mutex::new(());

#[derive(Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum VaultAction {
    Accounts,
    Find { account: String },
    Backup { account: String, uuid: String },
    Verify { account: String, uuid: String },
    Restore { account: String, uuid: String, current: String },
}

#[derive(Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum VaultReply {
    Accounts { accounts: Vec<VaultAccount> },
    Found { identities: Vec<String> },
    Saved,
    Verified,
    Restored { person: PersonStatus },
}

#[derive(Deserialize, Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct VaultAccount {
    #[serde(alias = "user_uuid")]
    id: String,
    email: String,
    url: String,
}

#[derive(Deserialize)]
struct Vault {
    id: String,
    #[serde(rename = "type", default)]
    kind: String,
}

#[derive(Deserialize)]
struct Item {
    id: String,
    vault: Vault,
    title: String,
    category: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    fields: Vec<Field>,
}

#[derive(Deserialize)]
struct Field {
    #[serde(default)]
    id: String,
    #[serde(rename = "type")]
    kind: String,
    value: Option<String>,
}

fn valid_id(id: &str) -> bool {
    id.len() == 26 && id.bytes().all(|c| c.is_ascii_alphanumeric())
}

impl Item {
    fn person(&self) -> Option<String> {
        if self.category != "LOGIN" || !self.tags.iter().any(|tag| tag == TAG) { return None; }
        let id = self.title.strip_prefix(TITLE)?;
        let canonical = uuid::Uuid::parse_str(id).ok()?.to_string();
        (id == canonical).then_some(canonical)
    }

    fn field(&self, id: &str, kind: &str) -> Result<&str> {
        let mut found = self.fields.iter().filter(|f| f.id == id);
        let field = found.next().ok_or_else(|| anyhow!(INVALID))?;
        ensure!(found.next().is_none() && field.kind == kind, INVALID);
        field.value.as_deref().ok_or_else(|| anyhow!(INVALID))
    }
}

// Never resolve a secret recipient against a workspace or a shell's PATH.
fn executable() -> Result<String> {
    let candidates = match os::current() {
        os::Os::MacOs => vec!["/opt/homebrew/bin/op".into(), "/usr/local/bin/op".into()],
        os::Os::Linux => vec!["/usr/bin/op".into(), "/usr/local/bin/op".into()],
        os::Os::Windows => {
            let mut paths = vec![r"C:\Program Files\1Password CLI\op.exe".to_string()];
            if let Some(base) = std::env::var_os("LOCALAPPDATA") {
                let path = Path::new(&base).join(r"Microsoft\WinGet\Links\op.exe");
                if path.is_absolute() { paths.push(path.to_string_lossy().into_owned()); }
            }
            paths
        }
    };
    candidates.into_iter().find(|p| Path::new(p).is_file())
        .ok_or_else(|| anyhow!(INSTALL))
}

fn overrides(names: impl Iterator<Item=OsString>) -> Vec<OsString> {
    names.filter(|k| k.to_string_lossy().to_ascii_uppercase().starts_with("OP_")).collect()
}

struct Op(String);

impl Op {
    fn invoke(&self, args: &[&str], input: &str) -> Result<String> {
        // Don't inherit a service account, Connect server, debug mode, session
        // token or alternate configuration from the shell that started Codealong.
        let unset = overrides(std::env::vars_os().map(|(k, _)| k));
        procs::run_stdin_without(&self.0, args, input, &unset, Duration::from_secs(90))
            .map_err(|_| setup())
    }

    // --reveal arrived in CLI 2.30. Check before creating an item we might
    // otherwise be unable to verify. This command needs no vault authorization.
    fn compatible(&self) -> Result<()> {
        let version = self.invoke(&["--version"], "")?;
        let mut parts = version.trim().split('.');
        let mut number = || parts.next().and_then(|n| n.parse::<u32>().ok()).ok_or_else(|| anyhow!(INSTALL));
        ensure!((number()?, number()?) >= (2, 30), INSTALL);
        Ok(())
    }

    fn run<T: DeserializeOwned>(&self, args: &[&str], input: &str) -> Result<T> {
        let mut args = args.to_vec();
        args.push("--format=json");
        if !os::is_windows() { args.push("--cache=false"); }
        let out = self.invoke(&args, input)?;
        serde_json::from_str(&out).map_err(|_| anyhow!("Unexpected response from 1Password. Check your 1Password CLI version."))
    }

    fn accounts(&self) -> Result<Vec<VaultAccount>> {
        let accounts: Vec<VaultAccount> = self.run(&["account", "list"], "")?;
        ensure!(!accounts.is_empty() && accounts.iter().all(|a| valid_id(&a.id)), setup());
        Ok(accounts)
    }

    fn personal(&self, account: &str, id: &str) -> Result<bool> {
        ensure!(valid_id(id), INVALID);
        let vault: Vault = self.run(&["vault", "get", id, "--account", account], "")?;
        ensure!(vault.id == id && !vault.kind.is_empty(), INVALID);
        Ok(vault.kind == "PERSONAL")
    }

    // Search only metadata for tagged logins. Even an exact copy in a shared
    // vault is ineligible. Never let the renderer supply an item or vault id.
    fn find(&self, account: &str) -> Result<BTreeMap<String, Vec<Item>>> {
        ensure!(valid_id(account), setup());
        let items: Vec<Item> = self.run(&["item", "list", "--account", account, "--categories", "Login", "--tags", TAG], "")?;
        let mut vaults = BTreeMap::new();
        let mut backups = BTreeMap::new();
        for item in items {
            let Some(uuid) = item.person() else { continue; };
            if !vaults.contains_key(&item.vault.id) {
                vaults.insert(item.vault.id.clone(), self.personal(account, &item.vault.id)?);
            }
            if !vaults[&item.vault.id] { continue; }
            backups.entry(uuid).or_insert_with(Vec::new).push(item);
        }
        Ok(backups)
    }

    // A duplicate for one person must never block recovery for someone else.
    fn lookup(&self, account: &str, uuid: &str) -> Result<Option<Item>> {
        let Some(mut items) = self.find(account)?.remove(uuid) else { return Ok(None); };
        ensure!(items.len() == 1, "Duplicate Codealong backups for this person. Check your 1Password items before continuing.");
        Ok(items.pop())
    }

    fn read(&self, account: &str, uuid: &str, item: &Item) -> Result<Keys> {
        ensure!(valid_id(&item.id) && valid_id(&item.vault.id), INVALID);
        let full: Item = self.run(&["item", "get", &item.id, "--vault", &item.vault.id, "--account", account, "--reveal"], "")?;
        ensure!(full.id == item.id && full.vault.id == item.vault.id && full.person().as_deref() == Some(uuid), INVALID);
        ensure!(full.field("username", "STRING")? == uuid, INVALID);
        let keys = Keys::decode(full.field("password", "CONCEALED")?).ok_or_else(|| anyhow!(INVALID))?;
        ensure!(keys.pin.uuid == uuid, INVALID);
        Ok(keys)
    }

    fn create(&self, account: &str, keys: &Keys) -> Result<Item> {
        let uuid = &keys.pin.uuid;
        // op item create without --vault targets the built-in Personal, Private
        // or Employee vault. A vault named "Private" could be a shared one.
        let template = serde_json::json!({
            "category": "LOGIN", "title": format!("{TITLE}{uuid}"), "tags": [TAG],
            "fields": [
                {"id":"username","label":"username","type":"STRING","purpose":"USERNAME","value":uuid},
                {"id":"password","label":"password","type":"CONCEALED","purpose":"PASSWORD","value":keys.code()}
            ]
        });
        let item: Item = self.run(&["item", "create", "-", "--account", account], &template.to_string())?;
        ensure!(item.person().as_ref() == Some(uuid) && self.personal(account, &item.vault.id)?, INVALID);
        Ok(item)
    }

    fn check(&self, account: &str, keys: &Keys, create: bool) -> Result<VaultReply> {
        let uuid = &keys.pin.uuid;
        let existing = self.lookup(account, uuid)?;
        let (item, reply) = match existing {
            Some(item) => (item, VaultReply::Verified),
            None if create => (self.create(account, keys)?, VaultReply::Saved),
            None => bail!("No backup for this person in this account. Choose another account or back up first."),
        };
        let recovered = self.read(account, uuid, &item)?;
        ensure!(recovered.seed == keys.seed, INVALID);
        Ok(reply)
    }
}

pub fn act(action: VaultAction) -> Result<VaultReply> {
    ensure!(!os::in_tests(), "No real vault in tests.");
    let _guard = BUSY.try_lock().map_err(|_| anyhow!("A 1Password request is already in progress."))?;
    let op = Op(executable()?);
    op.compatible()?;
    match action {
        VaultAction::Accounts => Ok(VaultReply::Accounts { accounts: op.accounts()? }),
        VaultAction::Find { account } => Ok(VaultReply::Found { identities: op.find(&account)?.into_keys().collect() }),
        VaultAction::Backup { ref account, ref uuid } | VaultAction::Verify { ref account, ref uuid } => {
            let keys = super::keys(false)?;
            ensure!(keys.pin.uuid == *uuid, "Your identity changed. Open settings again.");
            let reply = op.check(account, &keys, matches!(action, VaultAction::Backup { .. }))?;
            ensure!(super::keys(false)?.pin.uuid == *uuid, "Your identity changed. Open settings again.");
            Ok(reply)
        }
        VaultAction::Restore { account, uuid, current } => {
            let item = op.lookup(&account, &uuid)?.ok_or_else(|| anyhow!("Backup no longer available. Look again in 1Password."))?;
            let keys = op.read(&account, &uuid, &item)?;
            let person = super::status(super::restore(keys, Some(&current))?, None)?;
            Ok(VaultReply::Restored { person })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const ACCOUNT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaa";
    const VAULT: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbb";
    const ITEM: &str = "cccccccccccccccccccccccccc";

    fn mock(run: procs::stand_in::Runner) -> Op {
        procs::stand_in::set(Some(run));
        Op("fake-op".into())
    }

    fn login(keys: &Keys) -> Value {
        json!({"id":ITEM, "vault":{"id":VAULT}, "title":format!("{TITLE}{}", keys.pin.uuid),
            "category":"LOGIN", "tags":[TAG], "fields":[
                {"id":"username","type":"STRING","value":keys.pin.uuid},
                {"id":"password","type":"CONCEALED","value":keys.code()}
            ]})
    }

    #[test]
    fn incompatible_cli_fails_before_vault_access_and_credentials_are_not_inherited() {
        for (version, ok) in [("2.29.1", false), ("2.30.0", true), ("2.32.1\n", true), ("unexpected", false)] {
            let op = mock(Box::new(move |_, args, _, _| {
                assert_eq!(args, ["--version"]);
                Ok(version.into())
            }));
            assert_eq!(op.compatible().is_ok(), ok);
        }
        procs::stand_in::set(None);
        assert!(os::as_if(os::Os::MacOs, setup).to_string().contains("Files & Folders"));
        assert!(!os::as_if(os::Os::Linux, setup).to_string().contains("Files & Folders"));
        let vars = ["OP_CONNECT_HOST", "OP_SERVICE_ACCOUNT_TOKEN", "Op_Session_x", "OP_DEBUG", "PATH", "SHOP_HOST"];
        let removed = overrides(vars.into_iter().map(OsString::from));
        assert_eq!(removed, vars[..4].iter().map(OsString::from).collect::<Vec<_>>());
    }

    #[test]
    fn creates_once_over_stdin_and_verifies_by_reading_the_saved_item_back() {
        let keys = Keys::new([3;32]);
        let code = keys.code();
        let mut saved = None;
        let op = mock(Box::new(move |_, args, input, _| {
            assert!(!args.join(" ").contains(&code));
            assert!(args.contains(&"--format=json"));
            if args.starts_with(&["account", "list"]) {
                return Ok(json!([{"user_uuid":ACCOUNT,"account_uuid":"ignored","email":"me@example.org","url":"my.1password.com"}]).to_string());
            }
            assert!(args.windows(2).any(|pair| pair == ["--account",ACCOUNT]));
            if !args.starts_with(&["item","create"]) { assert_eq!(input, Some("")); }
            let value = match args {
                ["item","list", ..] => {
                    assert!(args.windows(2).any(|pair| pair == ["--tags",TAG]));
                    json!(saved.iter().collect::<Vec<&Value>>())
                }
                ["item","create","-", ..] => {
                    assert!(saved.is_none() && !args.contains(&"--vault"));
                    let mut item: Value = serde_json::from_str(input.unwrap()).unwrap();
                    assert_eq!(item["fields"][1]["type"],"CONCEALED");
                    assert_eq!(item["fields"][1]["value"],code);
                    item["id"] = json!(ITEM);
                    item["vault"] = json!({"id":VAULT});
                    saved = Some(item.clone());
                    item["fields"] = json!([]);
                    item
                }
                ["vault","get",VAULT, ..] => json!({"id":VAULT, "type":"PERSONAL"}),
                ["item","get",ITEM,"--vault",VAULT, ..] => {
                    assert!(args.contains(&"--reveal"));
                    saved.clone().unwrap()
                }
                _ => panic!("unexpected op command"),
            };
            Ok(value.to_string())
        }));
        assert_eq!(op.accounts().unwrap()[0].id, ACCOUNT);
        assert!(op.check(ACCOUNT, &keys, false).is_err());
        assert!(matches!(op.check(ACCOUNT, &keys, true), Ok(VaultReply::Saved)));
        assert!(matches!(op.check(ACCOUNT, &keys, true), Ok(VaultReply::Verified)));
        assert!(matches!(op.check(ACCOUNT, &keys, false), Ok(VaultReply::Verified)));
        let item = op.lookup(ACCOUNT, &keys.pin.uuid).unwrap().unwrap();
        assert!(op.read(ACCOUNT, &keys.pin.uuid, &item).unwrap().seed == keys.seed);
        procs::stand_in::set(None);
    }

    #[test]
    fn ignores_shared_copies_and_refuses_to_guess_between_duplicates() {
        let keys = Keys::new([5;32]);
        for kind in ["USER_CREATED", "PERSONAL"] {
            let item = login(&keys);
            let op = mock(Box::new(move |_, args, _, _| match args {
                ["item","list", ..] => Ok(json!([item,item]).to_string()),
                ["vault","get",VAULT, ..] => Ok(json!({"id":VAULT,"type":kind}).to_string()),
                _ => panic!("must not read secrets or create items"),
            }));
            if kind == "PERSONAL" {
                assert!(op.check(ACCOUNT, &keys, true).is_err());
                assert!(op.lookup(ACCOUNT, "someone else").unwrap().is_none());
            }
            else { assert!(op.find(ACCOUNT).unwrap().is_empty()); }
        }
        procs::stand_in::set(None);
    }

    #[test]
    fn rejects_damaged_swapped_and_moved_items_and_redacts_every_failure() {
        let keys = Keys::new([7;32]);
        let item: Item = serde_json::from_value(login(&keys)).unwrap();
        let other = Keys::new([9;32]);
        for field in ["password","username","title","type","vault","tag","broken","cancel"] {
            let mut data = login(&keys);
            match field {
                "password" => data["fields"][1]["value"] = json!(other.code()),
                "username" => data["fields"][0]["value"] = json!(other.pin.uuid),
                "title" => data["title"] = json!("other"),
                "type" => data["fields"][1]["type"] = json!("STRING"),
                "vault" => data["vault"]["id"] = json!(ACCOUNT),
                "tag" => data["tags"] = json!([]),
                _ => {}
            }
            let op = mock(Box::new(move |_, args, _, _| {
                assert!(args.starts_with(&["item","get"]));
                if field == "cancel" { bail!("CLI printed {data}"); }
                if field == "broken" { return Ok(json!(data.to_string()).to_string()); }
                Ok(data.to_string())
            }));
            let error = op.read(ACCOUNT, &keys.pin.uuid, &item).err().unwrap().to_string();
            assert!(!error.contains("CA1-"));
            assert!(op.find("--different-account").is_err());
        }
        procs::stand_in::set(None);
    }
}
