//! A targeted invitation requires a signature from the person in a team
//! the two people already share. The invitation proof is private to those
//! two computers. Neither team's directory includes the other team's alias.
use super::{account::Keys, team::{Local, Live, Room, TeamChange, token}};
use anyhow::{anyhow, ensure, Result};
use codealong_peer::replication::{digest, Stamp};
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct TeamContact {
    pub project: String,
    pub name: String,
    pub source: String,
    pub alias: String,
}

fn scope(source: &str, host: &str, room: &str) -> String {
    format!("project/{source}/invite/1/{host}/{room}")
}

fn challenge(actor: &str, nonce: &str) -> String {
    digest(format!("{actor}/{nonce}").as_bytes())
}

impl Local {
    pub(super) fn contacts(&self, target: &Room) -> Vec<TeamContact> {
        if target.host != self.me { return Vec::new(); }
        let mut out = vec![];
        for (project, r) in &self.rooms {
            if r.id == target.id || r.member(&self.me).is_err() || r.waiting.is_some() { continue; }
            for m in &r.members {
                if r.person_id(&m.id) != m.id || r.person_id(&self.me) == m.id || target.member(&m.id).is_ok() { continue; }
                if let Some(alias) = r.alias(&m.id) {
                    out.push(TeamContact { project: project.clone(), source: r.id.clone(), alias: alias.into(), name: m.name.clone() });
                }
            }
        }
        out
    }

    pub(super) fn invite_contact(&self, r: &mut Room, live: &mut Live, now: i64, source: String, alias: String, comment: bool) -> Result<String> {
        ensure!(self.contacts(r).iter().any(|c| c.source == source && c.alias == alias), "Select a current teammate.");
        let code = r.manage(live, TeamChange::Invite { comment }, now)?.unwrap();
        live.invitee = Some((alias, scope(&source, &r.host, &r.id)));
        Ok(format!("{code}.{source}"))
    }

    pub(super) fn join_team(&self, project: &str, name: &str, code: &str, keys: Option<&Keys>) -> Result<Room> {
        let code = code.trim();
        if code.split('.').count() != 5 { return Room::join(project, &self.me, name, code); }
        let (base, source) = code.rsplit_once('.').unwrap();
        let mut r = Room::join(project, &self.me, name, base)?;
        let old = self.rooms.values().find(|p| p.id == source && p.member(&self.me).is_ok() && p.member(&r.host).is_ok())
            .ok_or_else(|| anyhow!("Use this invitation on a computer that shares the original team."))?;
        let keys = keys.ok_or_else(|| anyhow!("Restore your identity first."))?;
        let authority = keys.authority(&old.host, source);
        ensure!(old.alias(old.person_id(&self.me)) == Some(&crate::peerproto::key_hex(&authority.public())),
            "Use the computer with your original identity.");
        let (_, nonce) = r.waiting.as_mut().unwrap();
        ensure!(token(nonce), "Invalid invitation.");
        let proof = Stamp::sign(&authority, &scope(source, &r.host, &r.id), 1, challenge(&self.me, nonce));
        *nonce = serde_json::to_string(&proof)?;
        Ok(r)
    }
}

impl Live {
    pub(super) fn accepts_invite(&self, expected: &str, actor: &str, secret: &str) -> bool {
        let Some((alias, scope)) = &self.invitee else { return secret == expected };
        if secret.len() > 1024 { return false; }
        let Ok(s) = serde_json::from_str::<Stamp>(secret) else { return false };
        &s.author == alias && s.hash == challenge(actor, expected) && s.revision == 1 && s.verify(scope).is_ok()
    }
}
