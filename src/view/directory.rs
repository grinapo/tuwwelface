//! The room directory.

use askama::Template;

use super::table::{Column, Key, KeyOf, Rows};
use super::{filters, link};
use crate::tuwunel::directory::PublicRoom;

/// Columns of the room directory.
pub(crate) const LIST: &[Column<KeyOf<PublicRoom>>] = &[
    Column::text("name", "Name", |r| Key::maybe_text(&r.name)),
    Column::text("alias", "Alias", |r| Key::maybe_text(&r.canonical_alias)),
    Column::text("id", "Room ID", |r| Key::text(&r.room_id)),
    Column::number("members", "Members", |r| {
        Key::count(Some(r.num_joined_members))
    }),
    Column::text("join", "Who can join", |r| Key::maybe_text(&r.join_rule)),
    Column::text("state", "State", |r| Key::text(&marks(r).join(" "))),
];

/// Properties of a room that are worth noting.
fn marks(room: &PublicRoom) -> Vec<&'static str> {
    [
        (room.room_type.as_deref() == Some("m.space"), "space"),
        (room.world_readable, "readable by all"),
        (room.guest_can_join, "open to guests"),
    ]
    .into_iter()
    .filter_map(|(is_set, name)| is_set.then_some(name))
    .collect()
}

/// All published rooms.
#[derive(Template)]
#[template(path = "directory.html")]
pub(crate) struct List<'a> {
    pub list: Rows<'a, PublicRoom>,
}
