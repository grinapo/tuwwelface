//! Names of rooms, for lists that contain only their IDs.

use std::collections::HashMap;
use std::sync::Arc;

use super::table::{Column, Key, KeyOf};
use crate::tuwunel::room::RoomList;

/// An answer that contains room IDs, and the list of all rooms to find their
/// names in.
pub struct WithNames<T> {
    /// The answer.
    pub value: T,
    rooms: Result<Arc<RoomList>, String>,
}

/// A room with its name, if that is known.
#[derive(Debug, PartialEq, Eq)]
pub struct NamedRoom<'a> {
    /// Room ID.
    pub id: &'a str,
    /// Name or main alias.
    pub name: Option<&'a str>,
}

/// A room in a table, and the relation of a user or server to it.
#[derive(Debug)]
pub(crate) struct RoomRow {
    pub id: String,
    /// Name or main alias.
    pub name: Option<String>,
    pub membership: String,
}

pub(crate) const ROOM_NAME: Column<KeyOf<RoomRow>> =
    Column::text("name", "Name", |r| Key::maybe_text(&r.name));
pub(crate) const ROOM_ID: Column<KeyOf<RoomRow>> =
    Column::text("id", "Room ID", |r| Key::text(&r.id));

/// Columns of rooms that all have the same relation.
pub(crate) const ROOMS: &[Column<KeyOf<RoomRow>>] = &[ROOM_NAME, ROOM_ID];

impl RoomRow {
    pub(super) fn new(room: NamedRoom, membership: &str) -> Self {
        Self {
            id: room.id.to_owned(),
            name: room.name.map(str::to_owned),
            membership: membership.to_owned(),
        }
    }
}

/// The rooms that a user or server is in.
pub(crate) fn joined_rows(rooms: &WithNames<Vec<String>>) -> Vec<RoomRow> {
    let names = rooms.names();
    let rows = rooms.value.iter().map(|id| names.find(id));
    rows.map(|room| RoomRow::new(room, "Joined")).collect()
}

/// Room names by ID.
pub struct Names<'a>(HashMap<&'a str, &'a str>);

impl<T> WithNames<T> {
    /// `rooms` is the complete list of rooms, or the reason why it is missing.
    pub fn new(value: T, rooms: Result<Arc<RoomList>, String>) -> Self {
        Self { value, rooms }
    }

    /// The names of all rooms. There are none if the list is missing.
    pub fn names(&self) -> Names<'_> {
        let rooms = self.rooms.iter().flat_map(|list| &list.rooms);
        Names(
            rooms
                .filter_map(|room| Some((room.room_id.as_str(), room.label()?)))
                .collect(),
        )
    }

    /// Why there are no names.
    pub fn problem(&self) -> Option<&str> {
        self.rooms.as_ref().err().map(String::as_str)
    }
}

impl<'a> Names<'a> {
    /// The room with this ID.
    pub fn find(&self, id: &'a str) -> NamedRoom<'a> {
        NamedRoom {
            id,
            name: self.0.get(id).copied(),
        }
    }
}
