//! Point a teammate at a session without giving agents general access to team
//! messaging. A preview and a send both resolve the live publication and the
//! recipient on the server. Only a fixed message and an opaque team link leave it.

use super::*;
use crate::{config::Config, model::Board};

#[derive(Debug, Serialize, serde::Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct SessionLink {
    pub project: String,
    pub recipient: String,
    pub computers: usize,
    pub title: Option<String>,
    pub conversation: bool,
    pub queued: bool,
    pub confirmation: Option<String>,
}

pub fn request(engine: &Handle, caller: Option<&str>, key: &str, to: &str, send: Option<&str>) -> Result<SessionLink> {
    let service = started(engine)?;
    let mut state = service.lock();
    let cfg = config::current()?;
    let board = engine.board();
    let (lane, _) = crate::decisions::own_row(&board.lanes, key)
        .ok_or_else(|| anyhow!("Choose a local, unarchived session on this computer."))?;
    let project = &lane.project;
    let mut local = state.local.clone();
    let room = local.rooms.get_mut(project).ok_or_else(|| anyhow!("This session has no project team."))?;
    let link = room.session_link(&local.me, &cfg, &board, caller, key, to, send, now_ms())?;
    if link.queued {
        local.save(&service.path)?;
        state.local = local;
        service.prompt();
    }
    Ok(link)
}

impl Room {
    // Match the person’s whole name first. Only use the first name as a
    // fallback, and never use the label of a linked computer.
    fn named_teammate(&self, me: &str, name: &str) -> Result<ProjectMember> {
        let name = name.trim().trim_start_matches('@').to_lowercase();
        ensure!(!name.is_empty(), "Give a teammate’s name.");
        let mine = self.person_id(me);
        let others = self.members.iter().filter(|m| m.id != mine && self.person_id(&m.id) == m.id);
        let exact = others.clone().any(|m| m.name.trim().to_lowercase() == name);
        let mut found = others.filter(|m| {
            let label = m.name.trim().to_lowercase();
            if exact { label == name } else { label.split_whitespace().next() == Some(&name) }
        });
        let recipient = found.next().ok_or_else(|| anyhow!("No teammate with that name in this project."))?;
        ensure!(found.next().is_none(), "More than one teammate matches. Use a unique full name.");
        Ok(recipient.clone())
    }

    /// The teammate `name` names, and each of their computers with its admission, once the team's
    /// membership covers them all.
    pub(super) fn reaches(&self, me: &str, name: &str) -> Result<(ProjectMember, BTreeMap<String, String>)> {
        let recipient = self.named_teammate(me, name)?;
        let devices = self.destinations(&recipient.id);
        ensure!(devices.contains_key(&recipient.id) &&
            devices.len() == self.members.iter().filter(|m| self.person_id(&m.id) == recipient.id).count(),
            "Waiting for the team’s membership to sync. Try again when it reconnects.");
        Ok((recipient, devices))
    }

    fn session_link(&mut self, me: &str, cfg: &Config, board: &Board, caller: Option<&str>, key: &str,
                    to: &str, send: Option<&str>, now: i64) -> Result<SessionLink> {
        self.member(me)?;
        ensure!(self.waiting.is_none() && self.publication.options.agent_links,
            "Session links are off. Only a person can allow agents to send links in Team settings → Sharing on this computer.");
        let view = self.publication.project_view(cfg, board);
        if let Some(agent) = caller {
            ensure!(view.keys.values().any(|k| k == agent), "Run this from a shared session in the same project.");
        }
        let id = view.keys.iter().find_map(|(id, k)| (k == key).then_some(id))
            .ok_or_else(|| anyhow!("This session isn't shared. Check Preview sharing in Team settings → Sharing."))?;
        let session = view.feed.session(id).ok_or_else(|| anyhow!("Session no longer available."))?;
        let (recipient, devices) = self.reaches(me, to)?;
        let link = TeamTopic::Session { owner: me.into(), id: id.clone() };
        // Pin the exact person, admissions, published session and access in the
        // preview. A renamed or replaced teammate must never inherit the send.
        let target = digest(&(&self.id, &recipient, &devices, self.alias(&recipient.id), &link, &session.title, session.conversation));
        let bucket = now / 300_000;
        let confirmation = |at: i64| self.publication.id("agent-link", &format!("{target}:{at}"));
        let mut result = SessionLink {
            project: self.publication.project().into(), recipient: recipient.name, computers: devices.len(),
            title: session.title.clone(), conversation: session.conversation,
            queued: false, confirmation: Some(confirmation(bucket)),
        };
        let Some(token) = send else { return Ok(result) };
        ensure!(token == confirmation(bucket) || token == confirmation(bucket - 1),
            "The preview expired or the session or recipient changed. Preview again without --send.");
        let body = "An agent shared this session.";
        let duplicate = |m: &TeamMessage| m.author == me && m.post.body == body && m.post.link.as_ref() == Some(&link)
            && matches!(&m.post.topic, TeamTopic::Direct { to } if devices.contains_key(to));
        ensure!(!self.outbox.iter().any(duplicate) && !self.direct.iter().any(|m| m.at >= now - 600_000 && duplicate(m)),
            "This session link is already queued or was sent recently.");
        let post = TeamPost {
            topic: TeamTopic::Direct { to: recipient.id.clone() }, body: body.into(), link: Some(link),
            anchor: None, reply: None, mention: vec![], action: PostAction::Discuss, carries: None,
        };
        self.direct_all(me, &recipient.id, &devices, post, now)?;
        result.queued = true;
        result.confirmation = None;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sharing::tests::example;

    const NOW: i64 = 940_000;
    const KEY: &str = "private-key";

    fn project() -> (Config, Board, Room) {
        let (cfg, b, publication) = example();
        let mut room = Room::create("P", "a", "Alex").unwrap();
        room.members.push(ProjectMember { id: "b".into(), name: "Sam Smith".into(), comment: false });
        room.host_admissions();
        room.publication = publication;
        room.publication.options.agent_links = true;
        (cfg, b, room)
    }

    #[test]
    fn the_preview_and_dm_expose_no_private_fields_and_only_the_link_is_queued() {
        let (cfg, b, mut r) = project();
        let preview = r.session_link("a", &cfg, &b, Some(KEY), KEY, "@sam", None, NOW).unwrap();
        assert!(!preview.queued && preview.title.is_none() && !preview.conversation && r.outbox.is_empty());
        let token = preview.confirmation.as_deref();
        assert!(token.is_some());
        let result = r.session_link("a", &cfg, &b, Some(KEY), KEY, "Sam Smith", token, NOW + 1).unwrap();
        assert!(result.queued && result.confirmation.is_none());
        assert_eq!(r.outbox.len(), 1);
        let post = &r.outbox[0].post;
        assert_eq!(post.topic, TeamTopic::Direct { to: "b".into() });
        assert_eq!(post.body, "An agent shared this session.");
        let Some(TeamTopic::Session {owner, id}) = &post.link else { panic!() };
        assert_eq!(owner, "a");
        assert_eq!(r.publication.project_view(&cfg, &b).keys[id], KEY);
        let data = serde_json::to_string(&(result, &preview, post)).unwrap();
        for private in [KEY, "customer details", &b.lanes[0].sessions[0].title] {
            if !private.is_empty() { assert!(!data.contains(private)); }
        }
        assert!(r.session_link("a", &cfg, &b, Some(KEY), KEY, "Sam", token, NOW + 2).is_err());
        r.direct.append(&mut r.outbox);
        assert!(r.session_link("a", &cfg, &b, Some(KEY), KEY, "Sam", token, NOW + 3).is_err());
        assert!(r.outbox.is_empty());
    }

    #[test]
    fn rechecks_publication_caller_and_recipient_at_send_time() {
        let (cfg, mut b, mut r) = project();
        let opts: PublishOptions = serde_json::from_str(r#"{"activity":true,"titles":true,"todos":false,"conversations":true}"#).unwrap();
        assert!(!opts.agent_links);
        for invalid in ["Alex", "@", "no match"] {
            assert!(r.session_link("a", &cfg, &b, None, KEY, invalid, None, NOW).is_err());
        }
        let preview = r.session_link("a", &cfg, &b, Some(KEY), KEY, "Sam", None, NOW).unwrap();
        let token = preview.confirmation.as_deref();
        let send = |room: &mut Room, board: &Board| room.session_link("a", &cfg, board, Some(KEY), KEY, "Sam", token, NOW);
        assert!(r.session_link("a", &cfg, &b, Some("private"), KEY, "Sam", token, NOW).is_err());
        assert!(r.session_link("a", &cfg, &b, Some(KEY), "outside", "Sam", token, NOW).is_err());
        assert!(r.session_link("a", &cfg, &b, Some(KEY), KEY, "Sam", token, NOW + 600_000).is_err());
        assert!(r.session_link("a", &cfg, &b, Some(KEY), KEY, "Sam", Some("made-up"), NOW).is_err());
        r.publication.options.agent_links = false;
        assert!(send(&mut r, &b).is_err());
        r.publication.options.agent_links = true;
        r.publication.options.conversations = true;
        assert!(send(&mut r, &b).is_err());
        r.publication.options.conversations = false;
        b.lanes[0].sessions[0].archived = true;
        assert!(send(&mut r, &b).is_err());
        b.lanes[0].sessions[0].archived = false;
        r.members.push(ProjectMember { id: "c".into(), name: "Sam".into(), comment: true });
        r.host_admissions();
        assert!(send(&mut r, &b).is_err());
        r.members.pop();
        r.identities.admissions.insert("b".into(), peerproto::nonce());
        assert!(send(&mut r, &b).is_err());
        assert!(r.outbox.is_empty());
    }

    #[test]
    fn exact_teammate_names_win_but_shared_first_names_are_ambiguous() {
        let (cfg, b, mut r) = project();
        r.members.push(ProjectMember { id: "c".into(), name: "Sam Lee".into(), comment: true });
        r.host_admissions();
        assert!(r.session_link("a", &cfg, &b, Some(KEY), KEY, "Sam", None, NOW).is_err());
        r.members[2].name = "Sam".into();
        let preview = r.session_link("a", &cfg, &b, Some(KEY), KEY, "@sAm", None, NOW).unwrap();
        assert_eq!(preview.recipient, "Sam");
        r.session_link("a", &cfg, &b, Some(KEY), KEY, "Sam", preview.confirmation.as_deref(), NOW).unwrap();
        assert_eq!(r.outbox[0].post.topic, TeamTopic::Direct { to: "c".into() });
    }

    #[test]
    fn recipient_is_one_person_with_all_admitted_computers() {
        let (cfg, b, mut r) = project();
        let owner = iroh::SecretKey::generate();
        let device = iroh::SecretKey::generate();
        let id = peerproto::key_hex(&owner.public());
        let other = peerproto::key_hex(&device.public());
        r.members[1].id = id.clone();
        r.members.push(ProjectMember { id: other.clone(), name: "Laptop".into(), comment: true });
        r.host_admissions();
        let preview = r.session_link("a", &cfg, &b, Some(KEY), KEY, "Sam", None, NOW).unwrap();
        let code = r.link_identity(&device, TeamChange::RequestIdentity { owner: id.clone() }).unwrap().unwrap();
        r.link_identity(&owner, TeamChange::ConfirmIdentity { device: other, code }).unwrap();
        assert!(r.session_link("a", &cfg, &b, Some(KEY), KEY, "Sam", preview.confirmation.as_deref(), NOW).is_err());
        assert!(r.session_link("a", &cfg, &b, Some(KEY), KEY, "Laptop", None, NOW).is_err());
        let updated = r.session_link("a", &cfg, &b, Some(KEY), KEY, "Sam", None, NOW).unwrap();
        assert_eq!(updated.computers, 2);
        let sent = r.session_link("a", &cfg, &b, Some(KEY), KEY, "Sam", updated.confirmation.as_deref(), NOW).unwrap();
        assert!(sent.queued);
        assert_eq!(r.outbox.len(), 2);
        assert_eq!(r.outbox[0].id, r.outbox[1].id);
    }
}
