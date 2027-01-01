//! The environment a session Codealong starts or resumes on a command line takes from the
//! settings: `[sessions.env]`, with its project's `env` over it name by name (config_types.rs
//! `SessionsCfg`, `ProjectCfg`). A terminal or tmux start gets it in the shell it types into
//! (start.rs `in_terminal`), before what its harness and Codealong set for the start themselves.
//! Claude Code's background service runs each job in a process it started earlier, with its own
//! environment, so a job takes it as `--settings`' `env` (claude/start.rs `settings_arg`),
//! which Claude Code puts over its settings files' `env` name by name (checked on 2.1.352). An
//! app's sessions keep the app's environment, and Codealong's own run in one agent process per
//! account, whatever their project, so they keep theirs too.

use std::path::Path;

use crate::config::Config;
use crate::model::Board;

/// Codealong's own variables (start.rs `SESSION_VAR`, `PROMPT_VAR`…), which the settings can't set.
const OWN: &str = "CODEALONG_";

/// A name a shell takes for a variable: letters, digits and `_`, not starting with a digit. A
/// terminal start writes `export NAME=…` (launch.rs), where any other name would be shell syntax.
fn variable_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A variable the settings may set: a shell's name for one, none of Codealong's own, and a value
/// an environment can hold.
fn settable(name: &str, value: &str) -> bool {
    variable_name(name) && !name.starts_with(OWN) && !value.contains('\0')
}

/// What a session in `project` takes: `[sessions.env]`, its project's `env` over it, in name
/// order. What can't be set is left out (`check` says why when the settings are saved).
pub fn of(cfg: &Config, project: Option<&str>) -> Vec<(String, String)> {
    let mut env = cfg.sessions.env.clone();
    if let Some(p) = project.and_then(|name| cfg.projects.iter().find(|p| p.name == name)) {
        env.extend(p.env.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    env.into_iter().filter(|(k, v)| settable(k, v)).collect()
}

/// What a session in `dir` takes, by the project of the worktree it's in (start.rs `lane_at`),
/// one Codealong is making inside a checkout going by that checkout's.
pub fn at(board: &Board, cfg: &Config, dir: &Path) -> Vec<(String, String)> {
    of(cfg, codealong_core::board::lane_at(board, dir).map(|l| l.project.as_str()))
}

/// `settings` with `own` after them, what a harness and Codealong set for a start themselves,
/// which goes over a variable of the same name.
pub fn under(settings: Vec<(String, String)>, own: &[(String, String)]) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = settings.into_iter().filter(|(k, _)| !own.iter().any(|(o, _)| o == k)).collect();
    env.extend(own.iter().cloned());
    env
}

/// Why `[sessions.env]` or a project's `env` can't be saved, in words.
pub fn check(cfg: &Config) -> std::result::Result<(), String> {
    let tables = std::iter::once(("[sessions.env]".to_string(), &cfg.sessions.env)).chain(cfg.projects.iter().map(|p| (format!("The {} project's env", p.name), &p.env)));
    for (table, env) in tables {
        for (name, value) in env {
            if name.starts_with(OWN) {
                return Err(format!("{table} sets {name}, which is Codealong's own; it can't be set there."));
            }
            if !variable_name(name) {
                return Err(format!("{table} sets {name:?}, which isn't a variable name: letters, digits and _, not starting with a digit."));
            }
            if value.contains('\0') {
                return Err(format!("{table}'s {name} holds a NUL character, which no environment can."));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ProjectCfg;
    use crate::model::Lane;
    use std::collections::BTreeMap;

    fn vars(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn project(name: &str, env: &[(&str, &str)]) -> ProjectCfg {
        ProjectCfg { name: name.into(), repos: vec![format!("github.com/{}/*", name.to_lowercase())], folders: vec![], chrome_profile: None, default: None, decisions: None, routing_prompt: None, default_bot: None, icon: None, env: vars(env), archive: None }
    }

    fn cfg() -> Config {
        let mut cfg = Config::default();
        cfg.sessions.env = vars(&[("GOMAXPROCS", "4"), ("NX_PARALLEL", "3")]);
        cfg.projects = vec![project("Northwind", &[("GOMAXPROCS", "2"), ("VITEST_MAX_WORKERS", "2")]), project("Atlas", &[])];
        cfg
    }

    fn pairs(env: &[(String, String)]) -> Vec<(&str, &str)> {
        env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()
    }

    #[test]
    fn a_projects_env_goes_over_the_sessions_one_name_by_name() {
        let cfg = cfg();
        assert_eq!(pairs(&of(&cfg, Some("Northwind"))), vec![("GOMAXPROCS", "2"), ("NX_PARALLEL", "3"), ("VITEST_MAX_WORKERS", "2")]);
        assert_eq!(pairs(&of(&cfg, Some("Atlas"))), vec![("GOMAXPROCS", "4"), ("NX_PARALLEL", "3")], "a project with none takes [sessions.env]'s");
        assert_eq!(pairs(&of(&cfg, None)), vec![("GOMAXPROCS", "4"), ("NX_PARALLEL", "3")], "so does a folder in no project");
        assert_eq!(pairs(&of(&cfg, Some("Kestrel"))), vec![("GOMAXPROCS", "4"), ("NX_PARALLEL", "3")], "and one the settings don't have");
        assert!(of(&Config::default(), Some("Northwind")).is_empty());
    }

    #[test]
    fn a_session_takes_the_env_of_the_project_its_worktree_is_in() {
        let cfg = cfg();
        let lane = |id: &str, project: &str| Lane { project: project.into(), ..crate::fixtures::lane(id, vec![]) };
        let board = Board { lanes: vec![lane("/w/northwind", "Northwind"), lane("/w/atlas", "Atlas")], ..Board::default() };
        assert_eq!(pairs(&at(&board, &cfg, Path::new("/w/northwind"))), vec![("GOMAXPROCS", "2"), ("NX_PARALLEL", "3"), ("VITEST_MAX_WORKERS", "2")]);
        assert_eq!(pairs(&at(&board, &cfg, Path::new("/w/atlas"))), vec![("GOMAXPROCS", "4"), ("NX_PARALLEL", "3")]);
        assert_eq!(pairs(&at(&board, &cfg, Path::new("/elsewhere"))), vec![("GOMAXPROCS", "4"), ("NX_PARALLEL", "3")], "a folder no worktree holds takes [sessions.env]'s");
    }

    #[test]
    fn what_the_start_sets_itself_goes_over_the_settings() {
        let own = vec![("CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG".to_string(), "1".to_string()), ("GOMAXPROCS".to_string(), "8".to_string())];
        let env = under(vec![("GOMAXPROCS".into(), "2".into()), ("NX_PARALLEL".into(), "2".into())], &own);
        assert_eq!(pairs(&env), vec![("NX_PARALLEL", "2"), ("CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG", "1"), ("GOMAXPROCS", "8")]);
        assert_eq!(pairs(&under(Vec::new(), &own)), pairs(&own));
    }

    #[test]
    fn only_a_shell_variable_that_isnt_codealongs_can_be_set() {
        let mut bad = cfg();
        assert_eq!(check(&bad), Ok(()));
        bad.sessions.env = vars(&[("CODEALONG_SESSION", "x")]);
        assert!(check(&bad).unwrap_err().contains("Codealong's own"));
        bad.sessions.env = vars(&[("NX PARALLEL", "2")]);
        assert!(check(&bad).unwrap_err().contains("isn't a variable name"));
        bad.sessions.env = BTreeMap::new();
        bad.projects[1].env = vars(&[("2FAST", "1")]);
        assert!(check(&bad).unwrap_err().starts_with("The Atlas project's env"));
        bad.projects[1].env = vars(&[("OK", "a\0b")]);
        assert!(check(&bad).unwrap_err().contains("NUL"));
        // A file edited by hand is read without the check: what can't be set is left out.
        bad.projects[1].env = vars(&[("CODEALONG_PROMPT", "x"), ("$(say hi)", "1"), ("RAYON_NUM_THREADS", "4"), ("_TAG", "v")]);
        assert_eq!(pairs(&of(&bad, Some("Atlas"))), vec![("RAYON_NUM_THREADS", "4"), ("_TAG", "v")]);
    }
}
