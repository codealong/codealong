//! A linked phone's Todos page. A todo can be a prompt for an agent, so only you can
//! write one from elsewhere, and only with remote control on. Another Mac, where an
//! agent may have asked, can't read or change them through these requests.

use codealong_peer::api::{self, params, TodoCard, TodoSection};
use serde_json::Value;

use super::{to_value, Call, From, Handle};
use crate::model::Board;
use crate::todos::{self, Todo, TodoOp, TodoPatch, TodoStatus};

pub(super) fn local_command(_: &Value) -> Result<(), String> {
    Err("Use codealong todo on the machine that keeps the todo.".into())
}

fn phone(c: &Call) -> Result<(), String> {
    if !matches!(c.from, From::Phone) {
        return Err("Only your linked phone or tablet can ask for todos on another machine.".into());
    }
    Ok(())
}

pub(super) fn list(engine: &Handle, c: &Call) -> Result<Value, String> {
    phone(c)?;
    let params::TodoList { done } = c.read()?;
    let board = engine.board();
    if board.loading {
        return Err("Codealong is still loading your todos.".into());
    }
    if board.todos_unreadable {
        return Err("Codealong couldn't read todos.json on this Mac.".into());
    }
    let cards: Vec<_> = board.todos.iter().filter(|t| t.archived_at.is_none() && (t.status == TodoStatus::Done) == done).map(|t| card(t, &board)).collect();
    // Leave room for the reply envelope. A line too long would drop the connection.
    if serde_json::to_vec(&cards).map_err(|e| e.to_string())?.len() > codealong_peer::proto::MAX_LINE - 1024 {
        return Err("This todo list is too large to send. Archive older todos on this Mac.".into());
    }
    to_value(cards)
}

fn card(t: &Todo, board: &Board) -> TodoCard {
    let section = match t.status {
        TodoStatus::Done => TodoSection::Done,
        _ if todos::is_waiting(t, &board.todos) => TodoSection::Waiting,
        _ if todos::is_in_review(t, &board.lanes) => TodoSection::Review,
        TodoStatus::InProgress => TodoSection::InProgress,
        TodoStatus::Todo => TodoSection::Ready,
    };
    TodoCard {
        id: t.id.clone(),
        title: t.title.clone(),
        description: t.description.clone(),
        project: t.project.clone(),
        section,
        status: match t.status {
            TodoStatus::Todo => api::TodoStatus::Todo,
            TodoStatus::InProgress => api::TodoStatus::InProgress,
            TodoStatus::Done => api::TodoStatus::Done,
        },
        version: todos::version(t),
        done_at: t.done_at.or_else(|| (t.status == TodoStatus::Done).then_some(t.updated_at)),
        due: t.due.clone(),
        labels: t.labels.iter().filter_map(|id| board.labels.iter().find(|l| &l.id == id).cloned()).collect(),
        sessions: t.sessions.clone(),
        note: t.waiting.as_ref().map(|w| &w.note).or_else(|| t.review.as_ref().map(|r| &r.note)).filter(|s| !s.is_empty()).cloned(),
        blocked_by: todos::blocked_by(t, &board.todos).iter().map(|d| d.title.clone()).collect(),
    }
}

pub(super) fn change(engine: &Handle, c: &Call) -> Result<Value, String> {
    phone(c)?;
    let (op, expected) = operation(c.read()?)?;
    engine.todo_at(op, Some(expected), std::time::Duration::from_secs(20))?;
    Ok(Value::Null)
}

/// Only these fields cross the link. The Mac keeps the clock, the links, the labels and the
/// waiting and review rules, exactly as for edits in a window here.
fn operation(change: params::TodoChange) -> Result<(TodoOp, todos::Expected), String> {
    use params::TodoChange::*;
    let (title, description, project) = match &change {
        Create { title, description, project, .. } => (Some(title), Some(description), Some(project)),
        Update { title, description, project, .. } => (title.as_ref(), description.as_ref(), project.as_ref()),
    };
    if title.is_some_and(|s| s.trim().is_empty() || s.chars().count() > todos::MAX_TITLE) {
        return Err(format!("Give the todo a title of at most {} characters.", todos::MAX_TITLE));
    }
    if description.is_some_and(|s| s.chars().count() > todos::MAX_DESCRIPTION) || project.is_some_and(|s| s.chars().count() > 200) {
        return Err("The description or project name is too long.".into());
    }
    Ok(match change {
        Create { id, title, description, project } => (TodoOp::Create { todo: Todo { id, title, description, project, ..Default::default() } }, todos::Expected::New),
        Update { id, version, title, description, project, status } => {
            let status = status.map(|s| match s {
                api::TodoStatus::Todo => TodoStatus::Todo,
                api::TodoStatus::InProgress => TodoStatus::InProgress,
                api::TodoStatus::Done => TodoStatus::Done,
            });
            let patch = TodoPatch { title, description, project, status, ..Default::default() };
            (TodoOp::Update { id, patch }, todos::Expected::Version(version))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::{answer, command_may_ask, typed};
    use serde_json::json;

    #[test]
    fn a_phone_reads_todos_in_order_with_their_sections_and_only_controls_can_write() {
        assert_eq!(api::reach(api::TODO_LIST), Some(api::Reach::Read));
        assert_eq!(api::reach(api::TODO_CHANGE), Some(api::Reach::Control));
        let todos = serde_json::from_value(json!([
            {"id":"a","title":"First","dependsOn":["b"]},
            {"id":"b","title":"Next","sessions":["claude:atlas:s1"]},
            {"id":"c","status":"in-progress","review":"Check it"},
            {"id":"d","status":"done"},
            {"id":"e","archivedAt":1}
        ])).unwrap();
        let engine = Handle::over(Board { todos, ..Default::default() });
        for method in [api::TODO_LIST, api::TODO_CHANGE] {
            assert!(answer(&engine, method, json!({}), false).unwrap_err().contains("linked phone"));
            assert!(command_may_ask(method, &json!({})).is_err());
        }
        let list = |done| typed::<Vec<TodoCard>>(answer(&engine, api::TODO_LIST, json!({"done":done}), true).unwrap()).unwrap();
        let rows = list(false);
        assert_eq!(rows.iter().map(|r| r.section).collect::<Vec<_>>(), [TodoSection::Waiting, TodoSection::Ready, TodoSection::Review]);
        assert_eq!(rows[0].blocked_by, ["Next"]);
        assert_eq!(rows[1].sessions, ["claude:atlas:s1"]);
        assert_eq!(rows[2].note.as_deref(), Some("Check it"));
        assert_eq!(list(true).iter().map(|r| r.id.clone()).collect::<Vec<_>>(), ["d"]);
    }

    #[test]
    fn a_phone_edits_only_what_it_changed_and_retries_create_once() {
        let mut store = todos::TodoStore::default();
        let mut apply = |p: Value| {
            let (op, at) = operation(typed(p).unwrap()).unwrap();
            (store.apply(op, &todos::LaneIndex::default(), 7).unwrap(), at)
        };
        let create = json!({"op":"create","id":"t-1","title":"Run tests","description":"All packages","project":"Atlas"});
        assert_eq!(apply(create.clone()), (true, todos::Expected::New));
        assert_eq!(apply(create), (false, todos::Expected::New));
        assert_eq!(apply(json!({"op":"update","id":"t-1","version":7,"title":"Build","status":"done"})), (true, todos::Expected::Version(7)));
        assert_eq!(apply(json!({"op":"update","id":"t-1","version":7,"status":"todo"})), (true, todos::Expected::Version(7)));
        let t = &store.todos[0];
        assert_eq!((&*t.title, &*t.description, &*t.project, t.status), ("Build", "All packages", "Atlas", TodoStatus::Todo));
        assert!(typed::<params::TodoChange>(json!({"op":"delete","id":"t-1"})).is_err());
        assert!(typed::<params::TodoChange>(json!({"op":"update","id":"t-1","version":7,"archived":true})).is_err());
    }
}
