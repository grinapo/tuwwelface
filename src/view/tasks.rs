//! Background tasks of the homeserver.

use askama::Template;

use super::table::{Column, Key, KeyOf, Rows};
use super::{filters, format, link};
use crate::tuwunel::server::Task;

/// Columns of the tasks.
pub(crate) const LIST: &[Column<KeyOf<Task>>] = &[
    Column::text("id", "Task ID", |t| Key::text(&t.id)),
    Column::text("action", "Action", |t| Key::text(action(t))),
    Column::text("target", "Target", |t| Key::maybe_text(&t.resource_id)),
    Column::text("state", "State", |t| Key::text(&t.status)),
    Column::text("started", "Scheduled", |t| Key::time(scheduled(t))),
];

const DELETE_ROOM: &str = "shutdown_and_purge_room";

/// What a task does, in words if it is known.
fn action(task: &Task) -> &str {
    match task.action.as_str() {
        DELETE_ROOM => "Delete room",
        "purge_history" => "Purge history of room",
        "redact_all_events" => "Redact events of user",
        other => other,
    }
}

/// When a task was scheduled, in milliseconds since 1970.
fn scheduled(task: &Task) -> Option<u64> {
    Some(task.timestamp_ms)
}

/// All tasks that the homeserver remembers.
#[derive(Template)]
#[template(path = "tasks/list.html")]
pub(crate) struct List<'a> {
    pub list: Rows<'a, Task>,
    /// Name of the homeserver.
    pub server: &'a str,
}

/// What is left of a room after the task that deleted it.
pub(crate) enum RoomLeft {
    /// The server does not know the room any more.
    Gone,
    /// The server still knows it.
    Known,
    /// It could not be asked.
    Unknown(String),
}

/// The state of one task. It is a part of the page of the task, and replaces
/// itself while the task runs.
#[derive(Template)]
#[template(path = "tasks/state.html")]
pub(crate) struct Progress<'a> {
    pub id: &'a str,
    /// Missing if the homeserver does not know the task.
    pub task: Option<&'a Task>,
    /// Name of the homeserver.
    pub server: &'a str,
    /// Told for a finished deletion of a room.
    pub room: Option<&'a RoomLeft>,
}

impl Progress<'_> {
    fn is_running(&self) -> bool {
        self.task.is_some_and(is_running)
    }
}

/// Whether a task has not finished yet.
pub(crate) fn is_running(task: &Task) -> bool {
    ["scheduled", "active"].contains(&task.status.as_str())
}

/// Whether the task is the finished deletion of a room. tuwunel reports such a
/// task as complete even if purging the room failed.
pub(crate) fn is_finished_deletion(task: &Task) -> bool {
    task.action == DELETE_ROOM && task.status == "complete"
}

/// The page of one task.
#[derive(Template)]
#[template(path = "tasks/task.html")]
pub(crate) struct Details<'a> {
    pub id: &'a str,
    pub progress: Progress<'a>,
}
