//! Room list and the pages of one room, except those with events.

use std::collections::HashMap;

use askama::Template;

use super::pager::Pager;
use super::room_names::NamedRoom;
use super::table::{Column, Header, Key, KeyOf};
use super::{Choice, filters, format, link};
use crate::tuwunel::id::UserId;
use crate::tuwunel::room::{ForwardExtremity, Hierarchy, Room, RoomEntry, RoomOrder};

/// Logical pages of a room, in the order of their menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomTab {
    /// Names, settings and numbers.
    Overview,
    /// Users in the room.
    Members,
    /// Current state.
    State,
    /// Everything that was sent.
    Messages,
    /// Files mentioned in the room.
    Media,
    /// Rooms below a space.
    Hierarchy,
    /// Events that new ones are attached to.
    Extremities,
    /// Changes that can be made.
    Actions,
}

impl RoomTab {
    /// All pages in menu order.
    pub const ALL: [Self; 8] = [
        Self::Overview,
        Self::Members,
        Self::State,
        Self::Messages,
        Self::Media,
        Self::Hierarchy,
        Self::Extremities,
        Self::Actions,
    ];

    /// Name in addresses. The overview has none, as it is the main page.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Overview => "",
            Self::Members => "members",
            Self::State => "state",
            Self::Messages => "messages",
            Self::Media => "media",
            Self::Hierarchy => "hierarchy",
            Self::Extremities => "forward-extremities",
            Self::Actions => "actions",
        }
    }

    /// Name shown to the administrator.
    pub fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Members => "Members",
            Self::State => "State",
            Self::Messages => "Messages",
            Self::Media => "Media",
            Self::Hierarchy => "Hierarchy",
            Self::Extremities => "Forward extremities",
            Self::Actions => "Actions",
        }
    }

    /// The page with this name in addresses.
    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|tab| !slug.is_empty() && tab.slug() == slug)
    }

    /// Address of this page for a room.
    pub fn address(self, room: &str) -> String {
        match self {
            Self::Overview => link::room(room),
            _ => format!("{}/{}", link::room(room), self.slug()),
        }
    }
}

/// Who sorts the room list by a column.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ListOrder {
    /// The homeserver.
    Server(RoomOrder),
    /// This program, which needs the complete list for it.
    Here(KeyOf<RoomEntry>),
}

/// Columns of the room list.
pub(crate) const LIST: &[Column<ListOrder>] = &[
    Column::text(
        "name",
        "Name",
        ListOrder::Here(|r| r.label().map_or(Key::Missing, Key::text)),
    ),
    Column::text("id", "Room ID", ListOrder::Here(|r| Key::text(&r.room_id))),
    Column::number("members", "Members", ListOrder::Server(RoomOrder::Members)),
    Column::number("local", "Local", ListOrder::Server(RoomOrder::LocalMembers)),
    Column::text(
        "state",
        "State",
        ListOrder::Here(|r| Key::text(&marks(r).join(" "))),
    ),
    Column::number(
        "version",
        "Version",
        ListOrder::Here(|r| version(&r.version)),
    ),
    Column::number(
        "events",
        "State events",
        ListOrder::Server(RoomOrder::StateEvents),
    ),
];

/// Columns of the members of a room.
pub(crate) const MEMBERS: &[Column<KeyOf<String>>] = &[
    Column::text("id", "User ID", |id| Key::text(id)),
    Column::text("server", "Server", |id| {
        UserId::parse(id).map_or(Key::Missing, |id| Key::text(id.server()))
    }),
];

/// Columns of the files of a room.
pub(crate) const MEDIA: &[Column<KeyOf<File>>] = &[
    Column::text("address", "Address", |file| Key::text(&file.address)),
    Column::text("origin", "Origin", |file| Key::text(file.origin())),
];

/// Columns of the forward extremities of a room.
pub(crate) const EXTREMITIES: &[Column<KeyOf<ForwardExtremity>>] = &[
    Column::text("id", "Event ID", |e| Key::text(&e.event_id)),
    Column::number("depth", "Depth", |e| Key::count(e.depth)),
    Column::number("group", "State group", |e| Key::count(e.state_group)),
    Column::text("time", "Time", |e| Key::time(e.received_ts)),
];

/// Versions are numbers, except experimental ones.
fn version(version: &Option<String>) -> Key {
    let number = version.as_deref().and_then(|text| text.parse().ok());
    number.map_or_else(|| Key::maybe_text(version), Key::Number)
}

/// Properties of a room that are worth noting, as shown in the list.
fn marks(room: &RoomEntry) -> Vec<&'static str> {
    [
        (room.is_space(), "space"),
        (room.encryption.is_some(), "encrypted"),
        (room.public == Some(true), "in directory"),
        (room.federatable == Some(false), "not federated"),
    ]
    .into_iter()
    .filter_map(|(is_set, name)| is_set.then_some(name))
    .collect()
}

/// Path to the room and the menu of the room's pages.
#[derive(Template)]
#[template(path = "rooms/intro.html")]
pub(crate) struct Intro<'a> {
    pub id: &'a str,
    pub name: Option<&'a str>,
    pub current: RoomTab,
}

/// The room list with its search form.
#[derive(Template)]
#[template(path = "rooms/list.html")]
pub(crate) struct List<'a> {
    pub search: &'a str,
    pub show: &'a [Choice],
    /// The chosen order as in the address, to be kept by the form.
    pub sort: &'a str,
    pub headers: &'a [Header],
    pub rooms: Vec<&'a RoomEntry>,
    pub pager: Pager,
}

#[derive(Template)]
#[template(path = "rooms/overview.html")]
pub(crate) struct Overview<'a> {
    pub room: &'a Room,
    pub server: &'a str,
}

#[derive(Template)]
#[template(path = "rooms/members.html")]
pub(crate) struct Members<'a> {
    pub server: &'a str,
    /// Users of other servers are left out.
    pub only_local: bool,
    /// Address of the same list with or without users of other servers.
    pub other_view: &'a str,
    pub headers: &'a [Header],
    pub members: Vec<&'a String>,
    pub pager: Pager,
}

/// A file mentioned in a room.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct File {
    /// `mxc://server/id`
    pub address: String,
    /// Uploaded to this homeserver.
    pub is_local: bool,
}

impl File {
    fn origin(&self) -> &'static str {
        if self.is_local {
            "this server"
        } else {
            "other server"
        }
    }
}

#[derive(Template)]
#[template(path = "rooms/media.html")]
pub(crate) struct Media<'a> {
    pub headers: &'a [Header],
    pub files: Vec<&'a File>,
    pub pager: Pager,
}

/// A space and the rooms directly below it.
pub(crate) struct Branch<'a> {
    pub space: NamedRoom<'a>,
    pub children: Vec<NamedRoom<'a>>,
}

#[derive(Template)]
#[template(path = "rooms/hierarchy.html")]
pub(crate) struct HierarchyView<'a> {
    /// Why the homeserver does not list the rooms.
    pub refused: Option<&'static str>,
    pub branches: Vec<Branch<'a>>,
    /// Address of the next part.
    pub next: Option<String>,
    /// Address of the first part, unless it is shown.
    pub first: Option<String>,
}

impl<'a> HierarchyView<'a> {
    /// The page for a room whose rooms below are not listed.
    pub fn refused(reason: &'static str) -> Self {
        Self {
            refused: Some(reason),
            branches: Vec::new(),
            next: None,
            first: None,
        }
    }

    pub fn new(hierarchy: &'a Hierarchy, first: Option<String>, next: Option<String>) -> Self {
        let rooms = &hierarchy.rooms;
        let names: HashMap<_, _> = rooms
            .iter()
            .filter_map(|room| Some((room.room_id.as_str(), room.label()?)))
            .collect();
        let named = |id: &'a str| NamedRoom {
            id,
            name: names.get(id).copied(),
        };
        let spaces = rooms.iter().filter(|room| !room.children.is_empty());
        let branches = spaces.map(|space| Branch {
            space: named(&space.room_id),
            children: space
                .children
                .iter()
                .map(|child| named(&child.room_id))
                .collect(),
        });
        Self {
            refused: None,
            branches: branches.collect(),
            next,
            first,
        }
    }
}

#[derive(Template)]
#[template(path = "rooms/extremities.html")]
pub(crate) struct Extremities<'a> {
    pub room: &'a str,
    pub headers: &'a [Header],
    pub events: Vec<&'a ForwardExtremity>,
    pub pager: Pager,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_have_unique_addresses() {
        for tab in RoomTab::ALL {
            let expected = (tab != RoomTab::Overview).then_some(tab);
            assert_eq!(RoomTab::from_slug(tab.slug()), expected);
        }
        assert_eq!(RoomTab::from_slug("overview"), None);
        assert_eq!(RoomTab::State.address("!a:x"), "/rooms/%21a%3Ax/state");
    }

    #[test]
    fn versions_are_sorted_as_numbers() {
        let key = |text: &str| version(&Some(text.to_owned()));
        assert!(key("9") < key("10"));
        assert!(key("12") < key("org.example.test"));
        assert_eq!(version(&None), Key::Missing);
    }
}
