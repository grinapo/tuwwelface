//! Other servers: how sending to them goes, and the rooms shared with them.

use serde::Deserialize;

use super::id::{ServerName, encode};
use super::{Answer, ApiError, Client, NO_LIMIT, Secret};

const PATH: &str = "/_synapse/admin/v1/federation/destinations";

/// Another server, and whether it can be reached.
#[derive(Debug, Deserialize)]
pub struct Destination {
    /// Name of the server.
    #[serde(rename = "destination")]
    pub server: String,
    /// Start of the current series of failures, in milliseconds since 1970.
    /// Missing if there is none.
    pub failure_ts: Option<u64>,
    /// Latest failure, in milliseconds since 1970; 0 if there is none.
    pub retry_last_ts: Option<u64>,
    /// Time to wait after the latest failure, in milliseconds.
    pub retry_interval: Option<u64>,
}

#[derive(Deserialize)]
struct Destinations {
    destinations: Vec<Destination>,
}

#[derive(Deserialize)]
struct SharedRooms {
    rooms: Vec<SharedRoom>,
}

#[derive(Deserialize)]
struct SharedRoom {
    room_id: String,
}

impl Client {
    /// Lists all servers that share a room with this one or recently failed.
    pub async fn destinations(&self, token: &Secret) -> Result<Answer<Vec<Destination>>, ApiError> {
        let path = format!("{PATH}?limit={NO_LIMIT}");
        let answer: Answer<Destinations> = self.get(token, &path).await?;
        Ok(answer.map(|answer| answer.destinations))
    }

    /// Returns the state of one server.
    pub async fn destination(
        &self,
        token: &Secret,
        server: &ServerName,
    ) -> Result<Answer<Destination>, ApiError> {
        let path = format!("{PATH}/{}", encode(server.as_str()));
        self.get(token, &path).await
    }

    /// Lists the IDs of all rooms shared with a server.
    pub async fn shared_rooms(
        &self,
        token: &Secret,
        server: &ServerName,
    ) -> Result<Answer<Vec<String>>, ApiError> {
        let server = encode(server.as_str());
        let path = format!("{PATH}/{server}/rooms?limit={NO_LIMIT}");
        let answer: Answer<SharedRooms> = self.get(token, &path).await?;
        Ok(answer.map(|answer| answer.rooms.into_iter().map(|room| room.room_id).collect()))
    }
}
