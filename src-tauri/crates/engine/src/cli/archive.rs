//! `codealong archive`: per-project transcript archiving to GCS, S3/R2, or a local folder.

use std::io::{self, IsTerminal, Read};

use anyhow::{bail, Result};
use clap::Subcommand;

use crate::config::ArchiveProvider;
use crate::transcript_archive::{self, ArchiveAction};

use super::*;

#[derive(Subcommand, Debug)]
pub(super) enum ArchiveCmd {
    /// Show configured archive targets, credential status, and per-project upload counts.
    Status,
    /// Build a session's scrubbed archive manifest locally and inspect redactions without uploading.
    Inspect {
        /// Session key, prefix, id, or `me`.
        session: String,
    },
    /// Run an archive pass now (use --dry-run to preview without uploading, --backfill to include active/un-idled sessions).
    Run {
        /// Limit to one project name.
        #[arg(long)]
        project: Option<String>,
        /// Limit to one session key or id.
        #[arg(long)]
        session: Option<String>,
        /// Preview what would upload without writing to the bucket or local ledger.
        #[arg(long)]
        dry_run: bool,
        /// Ignore the idle debounce wait and sweep eligible live + archived sessions immediately.
        #[arg(long)]
        backfill: bool,
        /// Re-upload even when the session's transcript and outcome fingerprints haven't changed.
        #[arg(long)]
        force: bool,
    },
    /// Verify authentication and write permissions for a named archive target.
    Test {
        /// Target name from `[[transcript_archive.targets]]`.
        target: String,
    },
    /// Store or remove S3 credentials in the OS keychain for a target (`auth = "keychain"`).
    Auth {
        /// Target name from `[[transcript_archive.targets]]`.
        target: String,
        /// AWS / R2 Access Key ID (for S3 targets; secret access key is read from stdin without echo, and optional STS session token from `AWS_SESSION_TOKEN` or line 2 of piped stdin).
        #[arg(long)]
        access_key: Option<String>,
        /// Remove the stored credentials for this target from the OS secret store.
        #[arg(long)]
        delete: bool,
    },
}

pub(super) fn archive_cmd(cmd: ArchiveCmd, c: &mut Client, json: bool) -> Result<()> {
    match cmd {
        ArchiveCmd::Status => archive_status(c, json),
        ArchiveCmd::Inspect { session } => archive_inspect(c, &session, json),
        ArchiveCmd::Run { project, session, dry_run, backfill, force } => archive_run(c, project, session, dry_run, backfill, force, json),
        ArchiveCmd::Test { target } => archive_test(c, &target, json),
        ArchiveCmd::Auth { target, access_key, delete } => archive_auth(c, &target, access_key, delete, json),
    }
}

fn archive_status(c: &mut Client, json: bool) -> Result<()> {
    let ov: transcript_archive::ArchiveOverview = if c.app.is_some() {
        c.call_server_typed("archive_status", serde_json::json!({}))?
    } else {
        let cfg = c.cfg()?.clone();
        let board = c.board()?.clone();
        transcript_archive::overview(&cfg, &board, None)
    };
    if json {
        return print_json(&ov);
    }
    if ov.targets.is_empty() {
        println!("No transcript archive targets configured. Add [[transcript_archive.targets]] and `archive = {{ target = \"...\" }}` on [[projects]] in config.toml.");
        return Ok(());
    }
    let t_rows: Vec<Vec<String>> = ov
        .targets
        .iter()
        .map(|t| vec![t.name.clone(), t.provider.as_str().into(), t.bucket.clone(), t.auth.as_str().into(), if t.has_credentials { "ok" } else { "missing" }.into()])
        .collect();
    print!("{}", table_text(&["TARGET", "PROVIDER", "BUCKET / PATH", "AUTH", "CREDENTIALS"], t_rows));
    if !ov.projects.is_empty() {
        println!();
        let p_rows: Vec<Vec<String>> = ov
            .projects
            .iter()
            .map(|p| {
                vec![
                    p.project.clone(),
                    p.target.clone(),
                    p.archived.to_string(),
                    p.pending.to_string(),
                    p.skipped_boundary.to_string(),
                    p.quarantined.to_string(),
                    p.failed.to_string(),
                    p.last_uploaded_at.map(|ts| ago(now_ms().saturating_sub(ts))).unwrap_or_else(|| "-".into()),
                ]
            })
            .collect();
        print!("{}", table_text(&["PROJECT", "TARGET", "ARCHIVED", "PENDING", "BOUNDARY SKIP", "QUARANTINED", "FAILED", "LAST"], p_rows));
    }
    Ok(())
}

fn archive_inspect(c: &mut Client, session_arg: &str, json: bool) -> Result<()> {
    let key = resolve_session_key(c, session_arg)?;
    let report: transcript_archive::InspectReport = c.call_server_typed("archive_inspect", serde_json::json!({ "session": key }))?;
    if json {
        return print_json(&report);
    }
    println!("Session:     {}", report.session_key);
    println!("Project:     {} -> target {}", report.project, report.target);
    println!("Manifest:    {}", report.manifest_key);
    println!("Size:        {} B raw -> {} B gzip ({} blob(s))", report.raw_bytes, report.compressed_bytes, report.manifest.blobs.len());
    println!("Redactions:  {} total ({} images stripped){}", report.manifest.redaction.total_redactions, report.manifest.redaction.images_stripped, if report.would_quarantine { " [WOULD QUARANTINE]" } else { "" });
    for (rule, count) in &report.manifest.redaction.counts_by_rule {
        println!("  - {rule}: {count}");
    }
    if let Some(git) = &report.manifest.git {
        println!("Git anchor:  {} (start: {}, end: {})", git.remote_anchor_sha.as_deref().unwrap_or("-"), git.start_head_sha.as_deref().unwrap_or("-"), git.end_head_sha.as_deref().unwrap_or("-"));
    }
    Ok(())
}

fn archive_run(c: &mut Client, project: Option<String>, session: Option<String>, dry_run: bool, backfill: bool, force: bool, json: bool) -> Result<()> {
    let session = match session {
        Some(s) => Some(resolve_session_key(c, &s)?),
        None => None,
    };
    // Wait without a fixed client timeout because `--backfill` over hundreds of sessions can take
    // several minutes; the read still returns immediately if the server finishes or closes.
    let summary: transcript_archive::ArchiveRunSummary = c.call_server_typed_within(
        "archive_run",
        serde_json::json!({ "project": project, "session": session, "dryRun": dry_run, "backfill": backfill, "force": force }),
        std::time::Duration::ZERO,
    )?;
    if json {
        return print_json(&summary);
    }
    let verb = if summary.dry_run { "Dry run" } else { "Archive" };
    println!(
        "{verb}: {} scanned, {} uploaded, {} manifest-only, {} unchanged, {} boundary-skipped, {} filtered, {} not-idle, {} quarantined, {} failed.",
        summary.scanned, summary.uploaded, summary.manifest_only, summary.unchanged, summary.skipped_boundary, summary.skipped_filter, summary.skipped_not_idle, summary.quarantined, summary.failed
    );
    if !summary.sessions.is_empty() {
        let rows: Vec<Vec<String>> = summary
            .sessions
            .iter()
            .map(|s| {
                vec![
                    s.session_key.clone(),
                    s.project.clone(),
                    action_word(s.action).into(),
                    if s.compressed_bytes > 0 { format!("{} KB", (s.compressed_bytes + 512) / 1024) } else { "-".into() },
                    s.redactions.to_string(),
                    s.error.clone().unwrap_or_default(),
                ]
            })
            .collect();
        print!("{}", table_text(&["SESSION", "PROJECT", "ACTION", "SIZE", "REDACTED", "NOTE"], rows));
    }
    Ok(())
}

fn archive_test(c: &mut Client, target: &str, json: bool) -> Result<()> {
    let msg: String = c.call_server_typed("archive_test", serde_json::json!({ "target": target }))?;
    if json {
        return print_json(&serde_json::json!({ "target": target, "ok": true, "message": msg }));
    }
    println!("{msg}");
    Ok(())
}

fn archive_auth(c: &mut Client, target_name: &str, access_key: Option<String>, delete: bool, json: bool) -> Result<()> {
    let cfg = c.cfg()?.clone();
    let target = cfg
        .transcript_archive
        .target(target_name)
        .ok_or_else(|| anyhow!("No transcript archive target named {target_name:?} in config.toml."))?;
    if delete {
        c.call_server_typed::<()>("archive_delete_s3_credentials", serde_json::json!({ "target": target_name }))?;
        if json {
            return print_json(&serde_json::json!({ "target": target_name, "deleted": true }));
        }
        println!("Removed stored credentials for {target_name}.");
        return Ok(());
    }
    if target.provider != ArchiveProvider::S3 {
        bail!(
            "Target {target_name:?} uses provider {:?} (auth = {:?}); run `gcloud auth application-default login` or `gcloud auth login` instead of storing static keys.",
            target.provider.as_str(),
            target.effective_auth().as_str()
        );
    }
    let ak = match access_key {
        Some(k) if !k.trim().is_empty() => k.trim().to_string(),
        _ => bail!("Pass `--access-key <ID>` and enter or pipe the Secret Access Key on stdin (so secrets stay off the command line)."),
    };
    let (secret, piped_token) = if io::stdin().is_terminal() {
        let s = crate::os::tty::read_secret_line("Secret access key: ")?;
        (s.trim().to_string(), None)
    } else {
        let mut buf = String::new();
        io::stdin().read_to_string(&mut buf)?;
        let mut lines = buf.lines().map(str::trim);
        let s = lines.next().unwrap_or("").to_string();
        let tok = lines.next().filter(|t| !t.is_empty()).map(String::from);
        (s, tok)
    };
    if secret.is_empty() {
        bail!("Secret access key on stdin was empty.");
    }
    let session_token = piped_token.or_else(|| std::env::var("AWS_SESSION_TOKEN").ok().filter(|s| !s.trim().is_empty()));
    c.call_server_typed::<()>(
        "archive_set_s3_credentials",
        serde_json::json!({ "target": target_name, "accessKeyId": ak, "secretAccessKey": secret, "sessionToken": session_token }),
    )?;
    if json {
        return print_json(&serde_json::json!({ "target": target_name, "saved": true }));
    }
    println!("Saved S3 credentials for {target_name} in the OS secret store.");
    Ok(())
}

fn resolve_session_key(c: &mut Client, arg: &str) -> Result<String> {
    if arg == "me" {
        return find_me(c)?.0.ok_or_else(|| anyhow!("Couldn't determine which session is running this command."));
    }
    let board = c.board()?.clone();
    for lane in &board.lanes {
        if let Some(s) = lane.sessions.iter().find(|s| s.key == arg || s.id == arg || s.key.starts_with(arg)) {
            return Ok(s.key.clone());
        }
    }
    if let Some((s, _)) = c.archived_by_key(arg)? {
        return Ok(s.key);
    }
    Ok(arg.to_string())
}

fn action_word(a: ArchiveAction) -> &'static str {
    match a {
        ArchiveAction::Uploaded => "uploaded",
        ArchiveAction::WouldUpload => "would-upload",
        ArchiveAction::ManifestOnly => "manifest-only",
        ArchiveAction::WouldUpdateManifest => "would-update-manifest",
        ArchiveAction::Unchanged => "unchanged",
        ArchiveAction::SkippedBoundary => "skipped-boundary",
        ArchiveAction::SkippedFilter => "skipped-filter",
        ArchiveAction::SkippedNotIdle => "not-idle",
        ArchiveAction::SkippedNoRecords => "no-records",
        ArchiveAction::Quarantined => "quarantined",
        ArchiveAction::Failed => "failed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_archive_cli_subcommands() {
        let parsed = Cli::try_parse_from(["codealong", "archive", "status"]).unwrap();
        assert!(matches!(parsed.cmd, Cmd::Archive { cmd: ArchiveCmd::Status }));

        let parsed = Cli::try_parse_from(["codealong", "archive", "run", "--project", "Demo", "--dry-run", "--backfill"]).unwrap();
        let Cmd::Archive { cmd: ArchiveCmd::Run { project, dry_run, backfill, force, .. } } = parsed.cmd else { panic!() };
        assert_eq!(project.as_deref(), Some("Demo"));
        assert!(dry_run && backfill && !force);

        let parsed = Cli::try_parse_from(["codealong", "archive", "auth", "r2", "--access-key", "AK123"]).unwrap();
        let Cmd::Archive { cmd: ArchiveCmd::Auth { target, access_key, delete } } = parsed.cmd else { panic!() };
        assert_eq!(target, "r2");
        assert_eq!(access_key.as_deref(), Some("AK123"));
        assert!(!delete);
    }
}
