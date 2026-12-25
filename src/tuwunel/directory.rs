//! The room directory of the homeserver.

use serde::Deserialize;

use super::{Answer, ApiError, Client, NO_LIMIT, Secret};

/// A published room, as others see it in the directory.
#[derive(Debug, Deserialize)]
pub struct PublicRoom {
    /// Room ID.
    pub room_id: String,
    /// Name.
    pub name: Option<String>,
    /// Alias under which the room is published.
    pub canonical_alias: Option<String>,
    /// Description.
    pub topic: Option<String>,
    /// Number of members.
    #[serde(default)]
    pub num_joined_members: u64,
    /// Everybody can read the room without joining.
    #[serde(default)]
    pub world_readable: bool,
    /// Guests can join.
    #[serde(default)]
    pub guest_can_join: bool,
    /// Who can join, such as `public`.
    pub join_rule: Option<String>,
    /// Kind of room, such as `m.space`.
    pub room_type: Option<String>,
}

#[derive(Deserialize)]
struct PublicRooms {
    chunk: Vec<PublicRoom>,
}

impl Client {
    /// Lists all rooms published by this homeserver, those with the most
    /// members first. Other servers are not asked.
    pub async fn public_rooms(&self, token: &Secret) -> Result<Answer<Vec<PublicRoom>>, ApiError> {
        let path = format!("/_matrix/client/v3/publicRooms?limit={NO_LIMIT}");
        let answer: Answer<PublicRooms> = self.get(token, &path).await?;
        Ok(answer.map(|answer| answer.chunk))
    }
}
