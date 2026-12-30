//! Team todos belong to the room, never to a member's private Todo file. Anyone
//! who can post in a channel can edit the shared list. No session or worktree
//! reference, agent action, attachment or private todo id is accepted here.
//!
//! Use the existing public log so old computers can carry the same signed bytes
//! and hosted rooms can queue edits. They see ordinary readable #general posts.
//! Only a versioned anchor on that channel identifies a record, never chat text.
//! Replies point to the previous edit of ONE field. This gives each field its
//! own history independent of wall clocks, arrival order and other fields.
use std::collections::{BTreeMap, VecDeque};

use anyhow::{bail, ensure, Result};
use codealong_peer::sharing::{PostAction, TeamMessage, TeamPost, TeamTopic};
use serde::{Deserialize, Serialize};
use super::team::{token, Room};

const PREFIX: &str = "codealong.todo/1/";
const TITLE: &str = "Team todo: ";
const RENAME: &str = "Renamed todo: ";
const NOTES: &str = "Todo description: ";

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum TeamTodoStatus { #[default] Todo, InProgress, Done }

#[derive(Clone, Debug, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TeamTodoEdit {
    Create {
        title: String,
        #[serde(default)]
        #[cfg_attr(feature = "ts-bindings", ts(optional))]
        assignee: Option<String>,
    },
    Rename { after: String, title: String },
    Describe { after: String, description: String },
    Status { after: String, status: TeamTodoStatus },
    Assign { after: String, assignee: Option<String> },
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct TeamTodo {
    pub id: String,
    pub title: String,
    pub description: String,
    pub status: TeamTodoStatus,
    // The person's membership in this project, not a display name or a device.
    pub assignee: Option<String>,
    pub author: String,
    pub at: i64,
    pub versions: BTreeMap<String, String>,
    pub activity: Vec<TeamTodoEvent>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
pub struct TeamTodoEvent {
    pub author: String,
    pub at: i64,
    pub action: String,
}

fn tag(post: &TeamPost) -> Option<&str> {
    if post.action != PostAction::Discuss || post.link.is_some() || !post.mention.is_empty() { return None; }
    if !matches!(&post.topic, TeamTopic::Channel { name } if name == "general") { return None; }
    let anchor = post.anchor.as_deref()?.strip_prefix(PREFIX)?;
    let body = &post.body;
    if anchor == "create" {
        return (post.reply.is_none() && valid_title(body.strip_prefix(TITLE)?).is_ok()).then_some(anchor);
    }
    // Chat replies can inherit the entire anchor they answer. Bind edits to
    // their previous version so even a verbatim echo remains a chat reply.
    let (marker, parent) = anchor.rsplit_once('/')?;
    if post.reply.as_ref()?.get(..20)? != parent { return None; }
    let matches = match marker {
        "rename" => valid_title(body.strip_prefix(RENAME)?).is_ok(),
        "describe" => body.strip_prefix(NOTES)?.len() <= 8192,
        "todo" => body == "Marked as todo",
        "progress" => body == "Started work",
        "done" => body == "Marked done",
        "unassign" => body == "Cleared the assignee",
        _ => marker.strip_prefix("assign/").is_some_and(token) && !body.strip_prefix("Assigned to ")?.is_empty(),
    };
    matches.then_some(marker)
}

pub(super) fn record(m: &TeamMessage) -> bool {
    tag(&m.post).is_some()
}

impl Room {
    pub(super) fn todo_people(&self, me: &str) -> BTreeMap<String, String> {
        if self.member(me).is_err() || self.waiting.is_some() { return BTreeMap::new(); }
        self.members.iter().filter(|m| self.person_id(&m.id) == m.id).filter_map(|m| {
            let key = self.alias(&m.id).map(str::to_owned).or_else(|| self.admission_key(&m.id))?;
            Some((m.id.clone(), key))
        }).collect()
    }

    // Task records have a fixed shape understood by older peers. Keep the
    // notification a normal channel post in the same local transaction.
    pub(super) fn edit_todo(&mut self, me: &str, key: &iroh::SecretKey, id: Option<String>,
        edit: TeamTodoEdit, mention: Vec<String>, now: i64) -> Result<String> {
        let note = match &edit {
            TeamTodoEdit::Create { title, .. } | TeamTodoEdit::Rename { title, .. } => Some(format!("Team todo · {title}")),
            TeamTodoEdit::Describe { description, .. } => Some(format!("Team todo notes · {description}")),
            _ => None,
        };
        // Keep both operations on the same staged room. Older peers already
        // know how to merge these two records, including edits made offline.
        let assigned = match &edit {
            TeamTodoEdit::Create { assignee: Some(value), .. } => {
                ensure!(self.todo_people(me).values().any(|k| k == value), "That membership changed. Choose the assignee again.");
                Some(value.clone())
            }
            _ => None,
        };
        let id = self.change_todo(me, key, id, edit, now)?;
        if let Some(value) = assigned {
            let assign = TeamTodoEdit::Assign { after: id.clone(), assignee: Some(value) };
            self.change_todo(me, key, Some(id.clone()), assign, now)?;
        }
        if let Some(body) = note.filter(|_| !mention.is_empty()) {
            self.write(me, key, TeamPost {
                topic: TeamTopic::Channel { name: "general".into() }, action: PostAction::Discuss,
                body, anchor: None, reply: None, mention, link: None, carries: None,
            }, now)?;
        }
        Ok(id)
    }

    pub(super) fn change_todo(&mut self, me: &str, key: &iroh::SecretKey, id: Option<String>, edit: TeamTodoEdit, now: i64) -> Result<String> {
        self.member(me)?;
        ensure!(self.waiting.is_none(), "Wait for team approval.");
        let mut post = TeamPost {
            topic: TeamTopic::Channel { name: "general".into() }, action: PostAction::Discuss,
            body: String::new(), anchor: None, reply: None, mention: Vec::new(), link: None, carries: None,
        };
        let (field, after, marker, body) = match edit {
            TeamTodoEdit::Create { title, .. } => ("", None, "create".into(), format!("{TITLE}{}", valid_title(&title)?)),
            TeamTodoEdit::Rename { after, title } => ("title", Some(after), "rename".into(), format!("{RENAME}{}", valid_title(&title)?)),
            TeamTodoEdit::Describe { after, description } => {
                ensure!(description.len() <= 8192, "Keep the description under 8 KB.");
                ("description", Some(after), "describe".into(), format!("{NOTES}{description}"))
            }
            TeamTodoEdit::Status { after, status } => {
                let (marker, body) = match status {
                    TeamTodoStatus::Todo => ("todo", "Marked as todo"),
                    TeamTodoStatus::InProgress => ("progress", "Started work"),
                    TeamTodoStatus::Done => ("done", "Marked done"),
                };
                ("status", Some(after), marker.into(), body.into())
            }
            TeamTodoEdit::Assign { after, assignee } => {
                let (marker, body) = if let Some(value) = assignee {
                    let people = self.todo_people(me);
                    let Some((who, _)) = people.iter().find(|(_, k)| **k == value) else {
                        bail!("That membership changed. Choose the assignee again.");
                    };
                    (format!("assign/{value}"), format!("Assigned to {}", self.member(who)?.name))
                } else { ("unassign".into(), "Cleared the assignee".into()) };
                ("assignee", Some(after), marker, body)
            }
        };
        if let Some(parent) = after {
            let history = self.history.iter().flat_map(|h| h.logs.values().flatten().map(|r| &r.message));
            let list = collect(self.log.iter().chain(history).chain(&self.outbox));
            let task = list.iter().find(|t| Some(&t.id) == id.as_ref()).ok_or_else(|| anyhow::anyhow!("Team todo unavailable."))?;
            ensure!(*task.versions.get(field).unwrap_or(&task.id) == parent, "Someone edited this field. Review the latest value and try again.");
            post.reply = Some(parent);
        } else { ensure!(id.is_none(), "Choose a new todo."); }
        post.anchor = Some(match &post.reply {
            Some(parent) => format!("{PREFIX}{marker}/{}", parent.get(..20).ok_or_else(|| anyhow::anyhow!("Invalid todo version."))?),
            None => format!("{PREFIX}{marker}"),
        });
        post.body = body;
        self.write(me, key, post, now)?;
        if let Some(id) = id { return Ok(id); }
        self.latest_own(me)
    }
}

fn valid_title(title: &str) -> Result<&str> {
    let title = title.trim();
    ensure!(!title.is_empty() && title.chars().count() <= 240 && !title.contains(['\n','\r']), "Use a title of 1 to 240 characters.");
    Ok(title)
}

fn field(marker: &str) -> Option<&'static str> {
    match marker {
        "rename" => Some("title"),
        "describe" => Some("description"),
        "progress" | "todo" | "done" => Some("status"),
        "unassign" => Some("assignee"),
        s if s.strip_prefix("assign/").is_some_and(token) => Some("assignee"),
        _ => None,
    }
}

fn apply(task: &mut TeamTodo, m: &TeamMessage, marker: &str) -> Option<&'static str> {
    let body = &m.post.body;
    Some(match marker {
        "rename" => { task.title = valid_title(body.strip_prefix(RENAME)?).ok()?.into(); "renamed this todo" }
        "describe" => { task.description = body.strip_prefix(NOTES)?.into(); "edited the description" }
        "progress" => { task.status = TeamTodoStatus::InProgress; "started work" }
        "todo" => { task.status = TeamTodoStatus::Todo; "moved this back to Todo" }
        "done" => { task.status = TeamTodoStatus::Done; "marked this done" }
        "unassign" => { task.assignee = None; "cleared the assignee" }
        s => { task.assignee = Some(s.strip_prefix("assign/")?.into()); "changed the assignee" }
    })
}

fn event(m: &TeamMessage, action: &str) -> TeamTodoEvent {
    TeamTodoEvent { author: m.author.clone(), at: m.at, action: action.into() }
}

// Walk outwards from known creates. Missing parents can arrive in a later
// batch. Concurrent edits of one field converge by depth, then immutable id.
// A subsequent edit of the displayed value always takes precedence.
pub(super) fn collect<'a>(messages: impl Iterator<Item = &'a TeamMessage>) -> Vec<TeamTodo> {
    let mut children: BTreeMap<&str, Vec<&TeamMessage>> = BTreeMap::new();
    let mut roots = Vec::new();
    for m in messages {
        let Some(marker) = tag(&m.post) else { continue };
        if let Some(parent) = m.post.reply.as_deref() {
            if field(marker).is_some() { children.entry(parent).or_default().push(m); }
        } else if marker == "create" {
            if let Some(title) = m.post.body.strip_prefix(TITLE).and_then(|s| valid_title(s).ok()) {
                roots.push((m, title));
            }
        }
    }
    roots.sort_unstable_by_key(|(m, _)| (m.at, &m.id));
    for group in children.values_mut() { group.sort_unstable_by_key(|m| &m.id); }
    roots.into_iter().map(|(root, title)| {
        let mut task = TeamTodo {
            id: root.id.clone(), title: title.into(), description: String::new(), status: Default::default(),
            author: root.author.clone(), at: root.at, assignee: None, versions: BTreeMap::new(),
            activity: vec![event(root, "created this todo")],
        };
        let mut queue = VecDeque::from([(root.id.as_str(), None)]);
        while let Some((parent, previous)) = queue.pop_front() {
            let Some(edits) = children.remove(parent) else { continue };
            for m in edits {
                let marker = tag(&m.post).unwrap();
                let key = field(marker).unwrap();
                if previous.is_some_and(|k| k != key) { continue; }
                if let Some(action) = apply(&mut task, m, marker) {
                    task.versions.insert(key.into(), m.id.clone());
                    task.activity.push(event(m, action));
                    queue.push_back((&m.id, Some(key)));
                }
            }
        }
        task.activity.sort_by_key(|e| std::cmp::Reverse(e.at));
        task.activity.truncate(8);
        task
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::team::Live;
    use crate::peerproto;
    use codealong_peer::sharing::ProjectMember;
    use iroh::SecretKey;


    #[test]
    fn create_assigned_keeps_one_task_and_checks_membership_before_writing() {
        let key = SecretKey::generate();
        let me = peerproto::key_hex(&key.public());
        let mut room = Room::create("Work", &me, "Alex").unwrap();
        room.issue(&key).unwrap();
        let token = room.todo_people(&me)[&me].clone();
        let make = |value| TeamTodoEdit::Create { title: "Review".into(), assignee: Some(value) };
        assert!(room.edit_todo(&me, &key, None, make("expired".into()), vec![], 1).is_err());
        let id = room.edit_todo(&me, &key, None, make(token.clone()), vec![], 2).unwrap();
        let view = room.view(&me, &Live::default(), 3);
        assert_eq!(view.todos.len(), 1);
        assert_eq!(view.todos[0].id, id);
        assert_eq!(view.todos[0].assignee.as_ref(), Some(&token));
        assert!(view.messages.is_empty());
    }

    #[test]
    fn mentioned_todo_has_one_normal_notification_and_one_compatible_record() {
        let key = SecretKey::generate();
        let me = peerproto::key_hex(&key.public());
        let other = peerproto::key_hex(&SecretKey::generate().public());
        let mut room = Room::create("Work", &me, "Sam").unwrap();
        room.members.push(ProjectMember { name: "Alex".into(), id: other.clone(), comment: false });
        let create = TeamTodoEdit::Create { title: "Review with @Alex".into(), assignee: None };
        let id = room.edit_todo(&me, &key, None, create, vec![other.clone()], 1).unwrap();
        let view = room.view(&other, &Live::default(), 2);
        assert_eq!(view.todos.len(), 1);
        assert_eq!(view.todos[0].id, id);
        assert_eq!(view.messages.len(), 1);
        assert_eq!(view.messages[0].post.mention, [other]);
        assert_eq!(view.unread, [view.messages[0].id.clone()]);
    }

    #[test]
    fn replies_with_a_copied_anchor_stay_in_chat_and_do_not_edit_the_todo() {
        let key = SecretKey::generate();
        let me = peerproto::key_hex(&key.public());
        let other = peerproto::key_hex(&SecretKey::generate().public());
        let mut room = Room::create("Work", &me, "Sam").unwrap();
        room.members.push(ProjectMember { name: "Alex".into(), id: other.clone(), comment: false });
        let create = TeamTodoEdit::Create { title: "Ship".into(), assignee: None };
        let id = room.change_todo(&me, &key, None, create, 1).unwrap();
        let edit = TeamTodoEdit::Status { after: id.clone(), status: TeamTodoStatus::Done };
        room.change_todo(&me, &key, Some(id.clone()), edit, 2).unwrap();
        let live = Live::default();
        let before = room.view(&me, &live, 2).todos;
        for (i, body) in [(0, "I can help"), (1, "Still working"), (1, "Marked done")] {
            let parent = &room.log[i];
            let post = TeamPost { reply: Some(parent.id.clone()), body: body.into(), ..parent.post.clone() };
            room.post(&other, post, 3).unwrap();
        }
        // Even a reply pointing to the same root must match the field's body.
        let changed = TeamPost { body: "Wait".into(), ..room.log[1].post.clone() };
        room.post(&other, changed, 4).unwrap();
        let after = room.view(&me, &live, 5);
        assert_eq!(after.todos, before);
        assert_eq!(after.messages.len(), 4);
        assert_eq!(after.unread.len(), 4);
        assert_eq!(room.badge(&me, None, 5), 4);
    }

    #[test]
    fn a_comment_an_older_build_makes_on_a_pr_is_neither_shown_nor_counted() {
        let key = SecretKey::generate();
        let (me, other) = (peerproto::key_hex(&key.public()), peerproto::key_hex(&SecretKey::generate().public()));
        let mut room = Room::create("Work", &me, "Sam").unwrap();
        room.members.push(ProjectMember { name: "Alex".into(), id: other.clone(), comment: true });
        let post = |topic| TeamPost { topic, body: "Does it need a test?".into(), reply: None, mention: vec![], link: None, action: PostAction::Discuss, anchor: None, carries: None };
        let pull = TeamTopic::Pull { repo: "northwind/shop".into(), number: 4 };
        room.post(&other, post(pull.clone()), 1).unwrap();
        room.post(&other, post(TeamTopic::Channel { name: "general".into() }), 2).unwrap();
        let view = room.view(&me, &Live::default(), 3);
        assert_eq!((view.messages.len(), view.unread.len(), room.badge(&me, None, 3)), (1, 1, 1));
        assert!(room.write(&me, &key, post(pull), 4).is_err(), "a PR is commented on on GitHub");
    }

    #[test]
    fn hosted_todos_queue_while_asleep_and_rejoining_cannot_inherit_assignments() {
        let key = SecretKey::generate();
        let other = SecretKey::generate();
        let (me, them) = (peerproto::key_hex(&key.public()), peerproto::key_hex(&other.public()));
        let mut host = Room::create("Work", &me, "Sam").unwrap();
        let guest = ProjectMember { name: "Alex".into(), id: them.clone(), comment: false };
        host.members.push(guest.clone());
        host.issue(&key).unwrap();
        let id = host.change_todo(&me, &key, None, TeamTodoEdit::Create { title: "Check this".into(), assignee: None }, 1).unwrap();
        let mut client = host.clone();
        let original = client.todo_people(&them)[&them].clone();
        client.change_todo(&them, &other, Some(id.clone()), TeamTodoEdit::Assign {
            after: id.clone(), assignee: Some(original.clone())
        }, 2).unwrap();
        client.change_todo(&them, &other, Some(id.clone()), TeamTodoEdit::Describe {
            after: id.clone(), description: "A note".into()
        }, 3).unwrap();
        let live = Live::default();
        let queued = client.view(&them, &live, 4);
        assert_eq!(queued.queued.len(), 2);
        assert!(queued.messages.is_empty());
        assert_eq!(queued.todos[0].description, "A note");
        for m in client.outbox {
            assert!(host.receive(&them, m.clone(), None, 10).unwrap());
            assert!(!host.receive(&them, m, None, 11).unwrap());
        }
        let saved: Room = serde_json::from_slice(&serde_json::to_vec(&host).unwrap()).unwrap();
        let task = &saved.view(&me, &live, 12).todos[0];
        assert_eq!(task.assignee.as_ref(), Some(&original));
        assert_eq!(task.description, "A note");
        assert_eq!(saved.badge(&me, None, 12), 0);
        host.remove(&mut Live::default(), &them).unwrap();
        host.members.push(guest);
        host.issue(&key).unwrap();
        assert_ne!(host.todo_people(&me)[&them], original);
        assert!(host.change_todo(&me, &key, Some(id.clone()), TeamTodoEdit::Assign {
            after: task.versions["assignee"].clone(), assignee: Some(original)
        }, 15).is_err());
        assert!(host.change_todo(&me, &key, None, TeamTodoEdit::Create { title: "   ".into(), assignee: None }, 16).is_err());
        host.revoked = true;
        assert!(host.change_todo(&me, &key, Some(id.clone()), TeamTodoEdit::Status {
            after: id, status: TeamTodoStatus::Done
        }, 17).is_err());
    }
}
