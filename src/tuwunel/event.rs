//! Events of rooms: messages, state and single events.

use serde::Deserialize;
use serde_json::Value;

use super::id::{EventId, RoomId, encode};
use super::{Answer, ApiError, Client, Secret};

/// An event of a room.
///
/// The server passes on what other servers and programs have sent, so only the
/// type is required.
#[derive(Debug, Deserialize)]
pub struct Event {
    /// ID of the event. Missing in the stored form of most room versions.
    #[serde(default)]
    pub event_id: String,
    /// Type, such as `m.room.message`.
    #[serde(rename = "type")]
    pub kind: String,
    /// User who sent the event.
    #[serde(default)]
    pub sender: String,
    /// Time in milliseconds since 1970, as claimed by the sender's server.
    pub origin_server_ts: Option<u64>,
    /// Which part of the state is set. Only state events have one, and it can
    /// be empty.
    pub state_key: Option<String>,
    /// Room of the event, where it is given.
    pub room_id: Option<String>,
    /// What the event says. The form depends on the type.
    #[serde(default)]
    pub content: Value,
    /// Additions of the homeserver.
    #[serde(default)]
    unsigned: Value,
}

impl Event {
    /// Whether the content was removed by a later event.
    pub fn is_redacted(&self) -> bool {
        let reason = self.unsigned.get("redacted_because");
        reason.is_some_and(|reason| !reason.is_null())
    }
}

/// In which direction events are read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    /// From the position into the past, the latest event first.
    #[default]
    Older,
    /// From the position towards the present, the oldest event first.
    Newer,
}

/// Which events are asked for.
#[derive(Clone, Debug)]
pub struct MessageQuery {
    /// Position between two events, as given in [`MessageList`]. Without one,
    /// reading starts at the latest event, or at the first one.
    pub from: Option<String>,
    /// Direction from that position.
    pub direction: Direction,
    /// Largest number of events to return.
    pub limit: u64,
}

/// A part of the events of a room.
#[derive(Debug, Deserialize)]
pub struct MessageList {
    /// The events in the direction in which they were read.
    #[serde(rename = "chunk")]
    pub events: Vec<Event>,
    /// Position from which reading in the same direction continues, if there
    /// may be more.
    pub end: Option<String>,
}

/// An event as stored by the homeserver.
#[derive(Debug)]
pub struct StoredEvent {
    /// The fields that all events have in common.
    pub event: Event,
    /// Everything, including fields for the exchange between servers.
    pub source: Value,
}

#[derive(Deserialize)]
struct State {
    state: Vec<Event>,
}

#[derive(Deserialize)]
struct Fetched {
    event: Value,
}

impl MessageQuery {
    fn to_path(&self, room: &RoomId) -> String {
        let direction = match self.direction {
            Direction::Older => 'b',
            Direction::Newer => 'f',
        };
        let mut path = format!(
            "/_synapse/admin/v1/rooms/{}/messages?dir={direction}&limit={}",
            encode(room.as_str()),
            self.limit
        );
        if let Some(from) = &self.from {
            path += &format!("&from={}", encode(from));
        }
        path
    }
}

impl Client {
    /// Reads events of a room, whether or not the user may see them there.
    ///
    /// When the start of the stored events is reached, the homeserver may ask
    /// other servers for older ones, and stores them.
    pub async fn messages(
        &self,
        token: &Secret,
        room: &RoomId,
        query: &MessageQuery,
    ) -> Result<Answer<MessageList>, ApiError> {
        self.get(token, &query.to_path(room)).await
    }

    /// Returns the complete current state of a room.
    pub async fn room_state(
        &self,
        token: &Secret,
        room: &RoomId,
    ) -> Result<Answer<Vec<Event>>, ApiError> {
        let path = format!("/_synapse/admin/v1/rooms/{}/state", encode(room.as_str()));
        let answer: Answer<State> = self.get(token, &path).await?;
        Ok(answer.map(|state| state.state))
    }

    /// Returns one event of any room.
    pub async fn event(
        &self,
        token: &Secret,
        event: &EventId,
    ) -> Result<Answer<StoredEvent>, ApiError> {
        let path = format!("/_synapse/admin/v1/fetch_event/{}", encode(event.as_str()));
        let answer: Answer<Fetched> = self.get(token, &path).await?;
        let source = answer.value.event;
        let event = Event::deserialize(&source).map_err(|_| ApiError::Unexpected {
            status: reqwest::StatusCode::OK,
            detail: "the event lacks its type or has fields of a wrong type".to_owned(),
        })?;
        Ok(Answer {
            value: StoredEvent { event, source },
            size: answer.size,
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn message_queries() {
        let room = RoomId::parse("!a/b:x").unwrap();
        let mut query = MessageQuery {
            from: None,
            direction: Direction::Older,
            limit: 100,
        };
        const START: &str = "/_synapse/admin/v1/rooms/%21a%2Fb%3Ax/messages";
        assert_eq!(query.to_path(&room), format!("{START}?dir=b&limit=100"));
        query.from = Some("-5&dir=b".to_owned());
        query.direction = Direction::Newer;
        let expected = format!("{START}?dir=f&limit=100&from=-5%26dir%3Db");
        assert_eq!(query.to_path(&room), expected);
    }

    #[test]
    fn redacted_events_are_recognised() {
        for (unsigned, expected) in [
            (
                json!({ "redacted_because": { "type": "m.room.redaction" } }),
                true,
            ),
            (json!({ "redacted_because": null }), false),
            (json!({ "age": 1 }), false),
            (json!(null), false),
            (json!([1]), false),
        ] {
            let event = json!({ "type": "x", "unsigned": unsigned });
            let event: Event = serde_json::from_value(event).unwrap();
            assert_eq!(event.is_redacted(), expected, "{unsigned}");
        }
    }
}
