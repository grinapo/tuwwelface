//! Rooms: list, details and everything that belongs to one room, except its
//! events.

use futures_util::future::join;
use serde::Deserialize;

use super::id::{RoomId, encode};
use super::{Answer, ApiError, Client, NO_LIMIT, Secret};

/// What the homeserver can sort rooms by.
///
/// It can also sort by name and other texts, but then rooms without a name
/// come first, and upper case before lower case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomOrder {
    /// Number of members.
    Members,
    /// Number of members from this homeserver.
    LocalMembers,
    /// Number of events in the current state.
    StateEvents,
}

/// Which part of the room list is asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomQuery {
    /// Text to look for in names and main aliases, without regard to case.
    pub search: String,
    /// Only rooms in the room directory, or only others.
    pub published: Option<bool>,
    /// Only rooms without members from this homeserver, or only others.
    pub empty: Option<bool>,
    /// Order, and whether it is descending. By default sorted by name.
    pub sort: Option<(RoomOrder, bool)>,
    /// Number of rooms to skip.
    pub from: u64,
    /// Largest number of rooms to return.
    pub limit: u64,
}

/// A part of the room list.
#[derive(Debug, Deserialize)]
pub struct RoomList {
    /// The rooms of this part.
    pub rooms: Vec<RoomEntry>,
    /// Number of rooms in all parts.
    #[serde(rename = "total_rooms")]
    pub total: u64,
}

/// A room as shown in the list.
#[derive(Debug, Deserialize)]
pub struct RoomEntry {
    /// Room ID.
    pub room_id: String,
    /// Name.
    pub name: Option<String>,
    /// Main alias, such as `#lounge:example.org`.
    pub canonical_alias: Option<String>,
    /// Number of members.
    #[serde(default)]
    pub joined_members: u64,
    /// Number of members from this homeserver.
    #[serde(default)]
    pub joined_local_members: u64,
    /// Room version.
    pub version: Option<String>,
    /// Algorithm, if the room is encrypted.
    pub encryption: Option<String>,
    /// Whether users of other servers can join.
    pub federatable: Option<bool>,
    /// Whether the room is in the room directory.
    pub public: Option<bool>,
    /// Number of events in the current state.
    #[serde(default)]
    pub state_events: u64,
    /// Kind of room, such as `m.space`.
    pub room_type: Option<String>,
}

impl RoomEntry {
    /// The name, or else the main alias.
    pub fn label(&self) -> Option<&str> {
        label(self.name.as_deref(), self.canonical_alias.as_deref())
    }

    /// Whether the room is a space, which groups other rooms.
    pub fn is_space(&self) -> bool {
        self.room_type.as_deref() == Some("m.space")
    }
}

/// Everything known about a room, except its events.
#[derive(Debug, Deserialize)]
pub struct RoomDetails {
    /// The fields that are also in the list.
    #[serde(flatten)]
    pub entry: RoomEntry,
    /// Description.
    pub topic: Option<String>,
    /// Address of the picture, `mxc://server/id`.
    pub avatar: Option<String>,
    /// Number of devices of the members from this homeserver.
    pub joined_local_devices: Option<u64>,
    /// User who created the room.
    pub creator: Option<String>,
    /// Who can join, such as `invite`.
    pub join_rules: Option<String>,
    /// Whether guests can join.
    pub guest_access: Option<String>,
    /// Who can read earlier messages.
    pub history_visibility: Option<String>,
    /// All members from this homeserver have left and forgotten the room.
    pub forgotten: Option<bool>,
    /// The room was closed in favour of another one.
    pub tombstoned: Option<bool>,
    /// The other room.
    pub replacement_room: Option<String>,
}

/// Whether local users are kept out of a room.
#[derive(Debug, Deserialize)]
pub struct Block {
    /// Nobody from this homeserver can join.
    pub block: bool,
    /// Administrator who blocked the room, if recorded.
    pub user_id: Option<String>,
}

/// Details of a room and whether it is blocked.
#[derive(Debug)]
pub struct Room {
    /// The details.
    pub details: RoomDetails,
    /// Comes from a request of its own, which can fail alone.
    pub block: Result<Block, ApiError>,
}

/// Files that are mentioned in the unencrypted events of a room, the latest
/// first, as `mxc://server/id`.
#[derive(Debug, Deserialize)]
pub struct RoomMedia {
    /// Files uploaded to this homeserver.
    pub local: Vec<String>,
    /// Files of other servers.
    pub remote: Vec<String>,
}

/// A part of the rooms below a space.
#[derive(Debug, Deserialize)]
pub struct Hierarchy {
    /// The space itself and rooms below it that the homeserver knows.
    pub rooms: Vec<HierarchyRoom>,
    /// Position of the next part.
    pub next_batch: Option<String>,
}

/// A room or space in a hierarchy.
#[derive(Debug, Deserialize)]
pub struct HierarchyRoom {
    /// Room ID.
    pub room_id: String,
    /// Name.
    pub name: Option<String>,
    /// Main alias.
    pub canonical_alias: Option<String>,
    /// The rooms directly below this one.
    #[serde(default, rename = "children_state")]
    pub children: Vec<ChildLink>,
}

impl HierarchyRoom {
    /// The name, or else the main alias.
    pub fn label(&self) -> Option<&str> {
        label(self.name.as_deref(), self.canonical_alias.as_deref())
    }
}

/// Names a room below a space.
#[derive(Debug, Deserialize)]
pub struct ChildLink {
    /// ID of the room below.
    #[serde(rename = "state_key")]
    pub room_id: String,
}

/// An event that no other event refers to yet. New events are attached to
/// these.
#[derive(Debug, Deserialize)]
pub struct ForwardExtremity {
    /// ID of the event.
    pub event_id: String,
    /// Number of the room state at this event.
    pub state_group: Option<u64>,
    /// Length of the chain of events up to this one.
    pub depth: Option<u64>,
    /// Time of the event in milliseconds since 1970. In spite of its name,
    /// tuwunel gives the time claimed by the sender's server.
    pub received_ts: Option<u64>,
}

#[derive(Deserialize)]
struct Members {
    members: Vec<String>,
}

#[derive(Deserialize)]
struct Extremities {
    results: Vec<ForwardExtremity>,
}

fn label<'a>(name: Option<&'a str>, alias: Option<&'a str>) -> Option<&'a str> {
    let given = |text: &&str| !text.trim().is_empty();
    name.filter(given).or(alias.filter(given))
}

fn path_of(room: &RoomId, part: &str) -> String {
    let room = encode(room.as_str());
    format!("/_synapse/admin/v1/rooms/{room}{part}")
}

impl RoomQuery {
    /// Asks for all rooms at once.
    pub fn complete() -> Self {
        Self {
            search: String::new(),
            published: None,
            empty: None,
            sort: None,
            from: 0,
            limit: NO_LIMIT,
        }
    }

    fn to_path(&self) -> String {
        let mut path = format!(
            "/_synapse/admin/v1/rooms?from={}&limit={}",
            self.from, self.limit
        );
        if let Some((order, descending)) = self.sort {
            let order = match order {
                RoomOrder::Members => "joined_members",
                RoomOrder::LocalMembers => "joined_local_members",
                RoomOrder::StateEvents => "state_events",
            };
            let direction = if descending { 'b' } else { 'f' };
            path += &format!("&order_by={order}&dir={direction}");
        }
        if !self.search.is_empty() {
            path += &format!("&search_term={}", encode(&self.search));
        }
        for (name, value) in [
            ("public_rooms", self.published),
            ("empty_rooms", self.empty),
        ] {
            if let Some(value) = value {
                path += &format!("&{name}={value}");
            }
        }
        path
    }
}

impl Client {
    /// Lists rooms known to the homeserver.
    pub async fn rooms(
        &self,
        token: &Secret,
        query: &RoomQuery,
    ) -> Result<Answer<RoomList>, ApiError> {
        self.get(token, &query.to_path()).await
    }

    /// Returns the details of a room, and whether it is blocked.
    pub async fn room(&self, token: &Secret, room: &RoomId) -> Result<Answer<Room>, ApiError> {
        let (details, block) = (path_of(room, ""), path_of(room, "/block"));
        let (details, block) = join(self.get(token, &details), self.get(token, &block)).await;
        Ok(details?.map(|details| Room {
            details,
            block: block.map(|block: Answer<Block>| block.value),
        }))
    }

    /// Whether the server knows the room.
    pub async fn room_exists(&self, token: &Secret, room: &RoomId) -> Result<bool, ApiError> {
        match self
            .get::<serde_json::Value>(token, &path_of(room, ""))
            .await
        {
            Ok(_) => Ok(true),
            Err(error) if error.has_code("M_NOT_FOUND") => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Lists the IDs of the users in a room, also those of other servers.
    pub async fn members(
        &self,
        token: &Secret,
        room: &RoomId,
    ) -> Result<Answer<Vec<String>>, ApiError> {
        let answer: Answer<Members> = self.get(token, &path_of(room, "/members")).await?;
        Ok(answer.map(|members| members.members))
    }

    /// Lists the files mentioned in a room.
    pub async fn room_media(
        &self,
        token: &Secret,
        room: &RoomId,
    ) -> Result<Answer<RoomMedia>, ApiError> {
        // This address has "room", unlike all the others.
        let path = format!("/_synapse/admin/v1/room/{}/media", encode(room.as_str()));
        self.get(token, &path).await
    }

    /// Lists the rooms below a space. Other servers are not asked.
    pub async fn hierarchy(
        &self,
        token: &Secret,
        room: &RoomId,
        from: Option<&str>,
    ) -> Result<Answer<Hierarchy>, ApiError> {
        let mut path = path_of(room, "/hierarchy");
        if let Some(from) = from {
            path += &format!("?from={}", encode(from));
        }
        self.get(token, &path).await
    }

    /// Lists the forward extremities of a room.
    pub async fn forward_extremities(
        &self,
        token: &Secret,
        room: &RoomId,
    ) -> Result<Answer<Vec<ForwardExtremity>>, ApiError> {
        let path = path_of(room, "/forward_extremities");
        let answer: Answer<Extremities> = self.get(token, &path).await?;
        Ok(answer.map(|answer| answer.results))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_queries() {
        const START: &str = "/_synapse/admin/v1/rooms";
        let mut query = RoomQuery::complete();
        let expected = format!("{START}?from=0&limit=9007199254740991");
        assert_eq!(query.to_path(), expected);
        query.from = 100;
        query.limit = 100;
        query.sort = Some((RoomOrder::LocalMembers, true));
        query.search = "a&dir=f".to_owned();
        query.published = Some(true);
        query.empty = Some(false);
        let expected = "?from=100&limit=100&order_by=joined_local_members&dir=b\
                        &search_term=a%26dir%3Df&public_rooms=true&empty_rooms=false";
        assert_eq!(query.to_path(), format!("{START}{expected}"));
    }

    #[test]
    fn blank_names_are_not_used() {
        assert_eq!(label(Some("Lounge"), Some("#a:x")), Some("Lounge"));
        assert_eq!(label(Some(" "), Some("#a:x")), Some("#a:x"));
        assert_eq!(label(None, Some("")), None);
    }
}
