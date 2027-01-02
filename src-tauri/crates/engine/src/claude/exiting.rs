//! Claude Code's "Exiting worktree session" dialog: what `/exit` asks before it exits a session
//! that holds a worktree it made for itself (`claude -w`), when it counts something removing the
//! worktree might lose (commits on its branch, uncommitted files, a name you gave the session).
//! Mark as done types `/exit` into such a session so its worktree goes with it (idle.rs `exit`),
//! so it's Codealong that brings the dialog up more often than not. What it counts doesn't say
//! whether anything would be lost: commits are counted from the one the worktree started at,
//! pushed and landed ones too (a branch rebased onto a moved `main` has dozens), a worktree a
//! `WorktreeCreate` hook made has no such commit, so it asks of that one whatever is in it, and
//! it asks of one whose HEAD went on to another branch with nothing counted at all. So Mark as
//! done answers Keep itself (`keep`), whatever it says, where it reads it off the terminal, and
//! then removes the worktree as Clean up worktree does where Codealong's own check finds nothing
//! in it would be lost (actions.rs
//! `own_worktree_after`). Keeping loses nothing, and its reasons change with its versions
//! (2.1.326 and 2.1.328 each added some), which Codealong would otherwise have to keep up with:
//! asked 2026-11-19, after three rounds of answering Remove for the reasons Codealong's check
//! stood for left a session that had landed everything asking, and coming back to Your turn,
//! because its HEAD was on a branch of its own. From 2.1.322's code, and in tmux (2026-11-10):
//!
//! - While it's up, the session's registry entry says `status: "waiting"`, `waitingFor: "dialog
//!   open"`, as it does for any command's dialog (`/model`, `/config`…), and its transcript says
//!   nothing: `/exit` is written down only once its dialog closes, and not at all when it's
//!   called off. So which dialog is up is read off its terminal (`launch::screen_of`), or, where
//!   that can't be read, known from Codealong having typed the `/exit` (`idle::exit_asked`)
//!   before the session began to wait.
//! - It shows its title, what removing would lose in a sentence that wraps, and its choices
//!   numbered, each followed by what it does, the cursor `❯` on Keep, then "Enter to confirm ·
//!   Esc to cancel":
//!
//!   ```text
//!      Exiting worktree session
//!      You have 1 commit on worktree-kestrel. The branch will be deleted if you remove the worktree.
//!      ❯ 1. Keep worktree    Stays at /Users/me/projects/northwind-app/.claude/worktrees/kestrel
//!        2. Remove worktree  All changes and commits will be lost.
//!      Enter to confirm · Esc to cancel
//!   ```
//!
//!   One started with `--tmux` offers three: "Keep worktree and tmux session", "Keep worktree,
//!   end tmux session" and "Remove worktree and tmux session".
//! - A choice's digit picks it at once, without Return: it keeps the worktree or removes it
//!   ("Removing worktree…" for as long as deleting its files takes), then exits. Escape calls the
//!   exit off: the session is back at its prompt, idle.

use std::path::Path;

use anyhow::{anyhow, bail, Result};
use codealong_peer::api::Choice;
use serde_json::Value;

use crate::harness::{Ctx, Pending, Question};
use crate::launch::Key;
use crate::model::Session;

use super::dialog::Dialog;
use super::registry::{RegistryEntry, DIALOG_OPEN};

/// The dialog's title, which starts it on the screen.
const TITLE: &str = "Exiting worktree session";

/// The choice that keeps the worktree, in a session not started with `--tmux`. One started with
/// it offers none by this name: its Keeps decide its tmux session too, and "end tmux session"
/// runs `tmux kill-session`, taking any other pane there with it, so its question stays yours.
const KEEP: &str = "Keep worktree";

/// How the id of the dialog's question starts: its process and when it began waiting follow, so
/// an answer never goes to a dialog that came up after the one it was meant for.
pub const EXIT_ID: &str = "exit-worktree:";

/// The dialog at the foot of a terminal's text (`launch::screen_of`), when that's what's up, read
/// from under its title as any of Claude Code's dialogs is (dialog.rs `titled`).
pub fn read(screen: &str) -> Option<Dialog> {
    super::dialog::titled(screen, TITLE)
}

/// The dialog as Codealong knows it without reading it, where its terminal can't be read and
/// Codealong typed the `/exit`: what one not started with `--tmux` offers. Its terminal says
/// what removing would lose. In one started with it, a 2 keeps the worktree.
fn assumed(worktree: &str) -> Dialog {
    let name = crate::util::file_name(Path::new(worktree));
    Dialog {
        title: TITLE.into(),
        says: format!("Claude Code asks whether to keep its worktree, {name}, before it exits: removing it would lose something, which its terminal says."),
        choices: vec![
            Choice { label: KEEP.into(), description: Some(format!("Stays at {worktree}")), recommended: false, preview: None },
            Choice { label: "Remove worktree".into(), description: Some("Its folder and branch are deleted, with what's only there.".into()), recommended: false, preview: None },
        ],
        on: 0,
    }
}

/// When the dialog the registry entry `reg` says is open came up, if it says one is.
fn dialog_since(reg: &RegistryEntry) -> Option<i64> {
    reg.status_updated_at.filter(|_| reg.waits_on(DIALOG_OPEN))
}

/// The account's registry as the board reads it: what the sessions Codealong typed an exit into
/// wait on now, so an exit's question is known by the dialog it brought up and no other
/// (`idle::exit_dialog_seen`).
pub fn saw(account: &str, entries: &[RegistryEntry]) {
    let now = crate::util::now_ms();
    for reg in entries {
        let key = Session::key_for(crate::model::Harness::Claude, account, &reg.session_id);
        if crate::idle::exit_asked(&key).is_some_and(|a| a.pid == reg.pid) {
            crate::idle::exit_dialog_seen(&key, dialog_since(reg), now);
        }
    }
}

/// The dialog up in the live session `s`, whose registry entry `reg` says a dialog is open
/// (`dialog::open`, which leaves out a background job: one is stopped rather than exited): what
/// its terminal shows (`screen`), or, where that can't be read, the one the `/exit` Codealong
/// typed brought up.
fn up(s: &Session, reg: &RegistryEntry, screen: Option<&str>) -> Option<Dialog> {
    if let Some(text) = screen {
        return read(text);
    }
    let since = dialog_since(reg)?;
    // The registry as read now, should the board not have read it since it changed.
    crate::idle::exit_dialog_seen(&s.key, Some(since), crate::util::now_ms());
    crate::idle::exit_asked(&s.key).filter(|a| a.pid == reg.pid && a.dialog == Some(since))?;
    Some(assumed(s.own_worktree.as_deref()?))
}

/// The id an answer names the dialog up in its registry entry `reg` by.
fn id_of(reg: &RegistryEntry) -> String {
    format!("{EXIT_ID}{}:{}", reg.pid, reg.status_updated_at.unwrap_or(0))
}

fn question_of(dialog: &Dialog) -> Question {
    let says = if dialog.says.is_empty() { "Keep its worktree?".to_string() } else { dialog.says.clone() };
    Question { question: says, header: Some("Exiting".into()), options: dialog.choices.clone(), multi_select: false, form: None }
}

/// The dialog up in `s`, as a question to answer with one of its choices (`Pending::exiting`):
/// `reg` and `screen` as `dialog::open` read them.
pub fn pending(ctx: &Ctx, s: &Session, reg: &RegistryEntry, screen: Option<&str>) -> Option<Pending> {
    let dialog = up(s, reg, screen)?;
    Some(Pending {
        id: id_of(reg),
        label: TITLE.into(),
        input: None,
        cannot: super::cannot_press(ctx, reg),
        always: false,
        no_once: false,
        plan: false,
        message: false,
        from_key: None,
        always_rule: None,
        questions: vec![question_of(&dialog)],
        terminal: None,
        schedule: None,
        exiting: true,
        dialog: false,
        move_to: None,
        wake: None,
        read: None,
        leaves: None,
        link: None,
        instance: None,
        no_message_answer: false,
        held: Vec::new(),
    })
}

/// The dialog `id` names, if it's still the one up in `s`.
fn still_up(ctx: &Ctx, s: &Session, id: &str) -> Result<(Dialog, RegistryEntry)> {
    let gone = || anyhow!("It isn't asking about its worktree any more.");
    let (reg, screen) = super::dialog::open(&ctx.account.home_path(), s).ok_or_else(gone)?;
    let dialog = up(s, &reg, screen.as_deref()).ok_or_else(gone)?;
    if id_of(&reg) != id {
        bail!("It's asking something else now. Look again before answering.");
    }
    Ok((dialog, reg))
}

/// Picks the choice `answers` names (its question's, keyed by the question as `pending` gave
/// it) by its digit.
pub fn answer(ctx: &Ctx, s: &Session, id: &str, answers: &Value) -> Result<String> {
    let (dialog, reg) = still_up(ctx, s, id)?;
    let labels = || dialog.choices.iter().map(|c| c.label.as_str()).collect::<Vec<_>>().join(" or ");
    let picked = answers.as_object().and_then(|a| a.values().next()).and_then(Value::as_str).ok_or_else(|| anyhow!("Pick {} first.", labels()))?;
    let Some(i) = dialog.choices.iter().position(|c| c.label == picked) else {
        bail!("It takes one of its choices, nothing else: {}.", labels());
    };
    pick(ctx, s, &reg, i)?;
    Ok(format!("Picked {picked}."))
}

/// Answers the dialog up in `s` with its Keep (`keeps`), as Mark as done does once its `/exit`
/// asks (idle.rs `keep_worktree`): whatever the dialog says, keeping loses nothing, and Mark as
/// done then removes the worktree itself where its own check finds nothing in it would be lost.
/// Only a dialog read off its terminal: one Codealong supposes (`assumed`), where the terminal
/// can't be read or a read failed, may be another dialog by now, whose first choice is something
/// else, so a key pressed there blind could do what nobody asked.
pub fn keep(ctx: &Ctx, s: &Session) -> Result<()> {
    let gone = || anyhow!("It isn't asking about its worktree, as far as its terminal shows.");
    let own = s.own_worktree.as_deref().ok_or_else(gone)?;
    let (reg, screen) = super::dialog::open(&ctx.account.home_path(), s).ok_or_else(gone)?;
    let dialog = read(screen.as_deref().ok_or_else(gone)?).ok_or_else(gone)?;
    let i = keeps(&dialog, own).ok_or_else(|| anyhow!("None of its choices is {KEEP} at {own}."))?;
    pick(ctx, s, &reg, i)
}

/// The choice of `dialog` that keeps the worktree at `own` and ends the session: its Keep, which
/// says it "Stays at" that worktree, the one Mark as done then removes by its check, not another
/// the session went on to. Lines that wrapped were joined with a space wherever they broke,
/// mid-path too, so a path with no space of its own is matched without the spaces; one with spaces
/// only as it is.
fn keeps(dialog: &Dialog, own: &str) -> Option<usize> {
    let squeezed = |text: &str| text.split_whitespace().collect::<String>();
    let stays = format!("Stays at {own}");
    let names_own = |d: &str| d == stays || (!own.contains(char::is_whitespace) && squeezed(d) == squeezed(&stays));
    dialog.choices.iter().position(|c| c.label == KEEP && c.description.as_deref().is_some_and(names_own))
}

/// Picks choice `i` of the dialog up in its registry entry `reg` by its digit.
fn pick(ctx: &Ctx, s: &Session, reg: &RegistryEntry, i: usize) -> Result<()> {
    let digit = u8::try_from(i + 1).ok().filter(|n| *n <= 9).ok_or_else(|| anyhow!("It offers more choices than Codealong picks among with a key. Answer it in its terminal."))?;
    super::press_in(&ctx.account.home_path(), s, reg, Key::Digit(digit), "Open it to answer.")?;
    Ok(())
}

/// Calls the exit off, as Escape does: the session is back at its prompt.
pub fn decline(ctx: &Ctx, s: &Session, id: &str) -> Result<String> {
    let (_, reg) = still_up(ctx, s, id)?;
    super::press_in(&ctx.account.home_path(), s, &reg, Key::Escape, "Open it to answer.")?;
    Ok("Called its exit off: it's back at its prompt.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dialog as tmux showed it (2026-11-10), with the frame above it.
    const SCREEN: &str = "\
 ▐▛███▛█   Claude Code v2.1.322
▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔
   Exiting worktree session
   You have 1 commit on worktree-kestrel. The branch will be deleted if you remove the worktree.
   ❯ 1. Keep worktree    Stays at /Users/me/projects/northwind-app/.claude/worktrees/kestrel
     2. Remove worktree  All changes and commits will be lost.
   Enter to confirm · Esc to cancel

";

    #[test]
    fn reads_what_it_says_and_its_choices() {
        let d = read(SCREEN).unwrap();
        assert_eq!(d.says, "You have 1 commit on worktree-kestrel. The branch will be deleted if you remove the worktree.");
        assert_eq!(
            d.choices,
            [
                Choice { label: "Keep worktree".into(), description: Some("Stays at /Users/me/projects/northwind-app/.claude/worktrees/kestrel".into()), recommended: false, preview: None },
                Choice { label: "Remove worktree".into(), description: Some("All changes and commits will be lost.".into()), recommended: false, preview: None },
            ]
        );
    }

    #[test]
    fn joins_lines_that_wrapped() {
        let narrow = "   Exiting worktree session\n   You have 2 uncommitted files and 1 commit on\n   worktree-kestrel. All will be lost if you remove.\n   ❯ 1. Keep worktree    Stays at\n                         /Users/me/projects/northwind-app/.claude/worktrees/kestrel\n     2. Remove worktree  All changes and commits will be lost.\n   Enter to confirm · Esc to cancel\n";
        let d = read(narrow).unwrap();
        assert_eq!(d.says, "You have 2 uncommitted files and 1 commit on worktree-kestrel. All will be lost if you remove.");
        assert_eq!(d.choices[0].description.as_deref(), Some("Stays at /Users/me/projects/northwind-app/.claude/worktrees/kestrel"));
    }

    #[test]
    fn reads_the_three_choices_of_one_started_in_tmux() {
        let tmux = "Exiting worktree session\nThis session was named \"atlas\". Keep the worktree to resume it later, or remove it to clean up.\n❯ 1. Keep worktree and tmux session  Stays at /w. Reattach with: tmux attach -t atlas\n  2. Keep worktree, end tmux session  Keeps worktree at /w, terminates tmux session.\n  3. Remove worktree and tmux session  Clean up the worktree directory.\nEnter to confirm · Esc to cancel";
        let labels: Vec<_> = read(tmux).unwrap().choices.into_iter().map(|c| c.label).collect();
        assert_eq!(labels, ["Keep worktree and tmux session", "Keep worktree, end tmux session", "Remove worktree and tmux session"]);
    }

    #[test]
    fn isnt_one_that_has_gone_or_another_dialog() {
        // Scrolled up, with the session's prompt under it.
        assert_eq!(read(&format!("{SCREEN}Worktree kept.\n❯ \n")), None);
        assert_eq!(read("   Select model\n   ❯ 1. Default  Opus\n     2. Haiku  Fastest\n   Enter to confirm · Esc to cancel\n"), None);
        assert_eq!(read("   Exiting worktree session\n   Removing worktree…\n"), None);
    }

    #[test]
    fn keeps_the_worktree_whatever_it_says() {
        let own = "/Users/me/projects/northwind-app/.claude/worktrees/kestrel";
        // Two terminals' dialogs, as the screen and as a session showed it on 2026-11-19: nothing
        // counted, HEAD gone on to a branch of its own.
        assert_eq!(keeps(&read(SCREEN).unwrap(), own), Some(0));
        let moved = "   Exiting worktree session\n   You are working in a worktree. Keep it to continue working there, or remove it to clean up. The\n   worktree is now on branch release-notes, which is kept either way.\n   ❯ 1. Keep worktree    Stays at /Users/me/projects/northwind-app/.claude/worktrees/kestrel\n     2. Remove worktree  Clean up the worktree directory.\n   Enter to confirm · Esc to cancel\n";
        assert_eq!(keeps(&read(moved).unwrap(), own), Some(0));
        // Narrower, its path wrapped.
        let narrow = "   Exiting worktree session\n   You have 68 commits on worktree-kestrel. The branch will be deleted if\n   you remove the worktree.\n   ❯ 1. Keep worktree    Stays at /Users/me/projects/northwind-app/.claude/\n                         worktrees/kestrel\n     2. Remove worktree  All changes and commits will be lost.\n   Enter to confirm · Esc to cancel\n";
        assert_eq!(keeps(&read(narrow).unwrap(), own), Some(0));
        // Another worktree than the one Mark as done would then remove: one the session went on to.
        assert_eq!(keeps(&read(SCREEN).unwrap(), "/Users/me/projects/northwind-app/.claude/worktrees/atlas"), None);
        // A path with spaces of its own is matched as it is, not squeezed into another's.
        let spaced = "/Users/me/projects/northwind-app/.claude/worktrees/release notes";
        assert_eq!(keeps(&read(&SCREEN.replace(own, spaced)).unwrap(), spaced), Some(0));
        assert_eq!(keeps(&read(&SCREEN.replace(own, &spaced.replace(' ', ""))).unwrap(), spaced), None);
        // Started with `--tmux`, whose Keeps decide its tmux session too (one ends it with every
        // pane in it): yours.
        let tmux = "Exiting worktree session\nThis session was named \"atlas\". Keep the worktree to resume it later, or remove it to clean up.\n❯ 1. Keep worktree and tmux session  Stays at /w. Reattach with: tmux attach -t atlas\n  2. Keep worktree, end tmux session  Keeps worktree at /w, ends tmux session.\n  3. Remove worktree and tmux session  Clean up the worktree directory.\nEnter to confirm · Esc to cancel";
        assert_eq!(keeps(&read(tmux).unwrap(), "/w"), None);
        // A dialog that offers no Keep is left alone.
        let other = Dialog { choices: vec![Choice { label: "Remove worktree".into(), description: None, recommended: false, preview: None }], ..read(SCREEN).unwrap() };
        assert_eq!(keeps(&other, own), None);
    }

    #[test]
    fn says_what_it_can_where_it_cant_read_the_terminal() {
        let d = assumed("/Users/me/projects/northwind-app/.claude/worktrees/kestrel");
        assert!(d.says.contains("kestrel"));
        assert_eq!(d.choices.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["Keep worktree", "Remove worktree"]);
        let q = question_of(&d);
        assert_eq!((q.header.as_deref(), q.multi_select), (Some("Exiting"), false));
    }
}
