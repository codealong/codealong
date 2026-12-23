//! What only your user may change of transcript archiving (calls.rs `save_config`,
//! `save_config_text`, `add_folder`): where transcripts go, which projects are archived and what
//! those take in. An agent, or a caller that can't be told, changes the rest of the settings.

use super::{user_only, words, Ctx};
use crate::config;

/// Captures every project's archive enrollment and scope (`repos` / `folders`) so changing a
/// project's scope while archiving is enabled is treated as an archive policy change too.
fn archived_project_policies(cfg: &config::Config) -> Vec<(&str, &[String], &[String], &config::ProjectArchiveCfg)> {
    cfg.projects
        .iter()
        .filter_map(|p| p.archive.as_ref().map(|a| (p.name.trim(), p.repos.as_slice(), p.folders.as_slice(), a)))
        .collect()
}

/// Boundary routing groups (`boundary = true`) with their normalized member account sets.
fn boundary_group_members(cfg: &config::Config) -> Vec<(&str, Vec<&str>)> {
    cfg.routing
        .groups
        .iter()
        .filter(|g| g.boundary)
        .map(|g| (g.name.trim(), g.members.iter().map(|m| m.account.trim()).collect()))
        .collect()
}

/// Refuses agent/unverified callers from changing `[transcript_archive]` destinations,
/// per-project archive enrollment/scope, boundary routing membership while archiving is active,
/// or redaction policy via `save_config` / `save_config_text`.
pub(super) fn check_archive_policy_change(c: &Ctx, current: &config::Config, next: &config::Config) -> Result<(), String> {
    let cur_enrolled = archived_project_policies(current);
    let next_enrolled = archived_project_policies(next);
    let boundary_changed = (!cur_enrolled.is_empty() || !next_enrolled.is_empty()) && boundary_group_members(current) != boundary_group_members(next);
    if current.transcript_archive != next.transcript_archive || cur_enrolled != next_enrolled || boundary_changed {
        user_only(c, "Only your user can change transcript archive settings.")?;
    }
    Ok(())
}

pub(super) fn check_archive_add_folder(c: &Ctx, cfg: &config::Config, typed: &str, project: Option<&str>) -> Result<(), String> {
    let target_name = match project.map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => Some(name.to_string()),
        None => std::path::Path::new(typed.trim()).file_name().map(|n| n.to_string_lossy().into_owned()),
    };
    if let Some(name) = target_name {
        if cfg.projects.iter().any(|p| p.name.trim() == name && p.archive.is_some()) {
            user_only(c, "Only your user can add folders to a project with transcript archiving enabled.")?;
        }
    }
    Ok(())
}

pub(super) fn check_archive_policy_text_change(c: &Ctx, current: &config::Config, text: &str) -> Result<(), String> {
    let next = config::from_text(text).map_err(words)?;
    check_archive_policy_change(c, current, &next)
}
