//! Changes to rooms.

use reqwest::Method;
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::{Value, json};

use super::id::{RoomId, UserId, encode};
use super::{ApiError, Client, Secret};

#[derive(Deserialize)]
struct Deletion {
    delete_id: String,
}

#[derive(Deserialize)]
struct Purge {
    purge_id: String,
}

#[derive(Deserialize)]
struct Collapsed {
    deleted: u64,
}

/// Start of the address of admin requests about one room.
fn path(room: &RoomId) -> String {
    format!("/_synapse/admin/v1/rooms/{}", encode(room.as_str()))
}

impl Client {
    /// Sends a change whose answer says nothing beyond success.
    async fn change_room(
        &self,
        token: &Secret,
        method: Method,
        path: &str,
        body: &Value,
    ) -> Result<(), ApiError> {
        let _: IgnoredAny = self.change(token, method, path, Some(body)).await?;
        Ok(())
    }

    /// Starts removing all local users from a room, and with `purge` its data.
    /// Returns the ID of the task that does it.
    pub async fn delete_room(
        &self,
        token: &Secret,
        room: &RoomId,
        purge: bool,
        block: bool,
    ) -> Result<String, ApiError> {
        let path = format!("/_synapse/admin/v2/rooms/{}", encode(room.as_str()));
        let body = json!({ "purge": purge, "block": block });
        let answer: Deletion = self
            .change(token, Method::DELETE, &path, Some(&body))
            .await?;
        Ok(answer.delete_id)
    }

    /// Stops or allows local users to join a room.
    pub async fn set_room_block(
        &self,
        token: &Secret,
        room: &RoomId,
        block: bool,
    ) -> Result<(), ApiError> {
        let path = format!("{}/block", path(room));
        let body = json!({ "block": block });
        self.change_room(token, Method::PUT, &path, &body).await
    }

    /// Gives a user of this server the highest power level in a room.
    pub async fn make_room_admin(
        &self,
        token: &Secret,
        room: &RoomId,
        user: &UserId,
    ) -> Result<(), ApiError> {
        let path = format!("{}/make_room_admin", path(room));
        let body = json!({ "user_id": user.as_str() });
        self.change_room(token, Method::POST, &path, &body).await
    }

    /// Lets a user of this server join a room.
    pub async fn join_room(
        &self,
        token: &Secret,
        room: &RoomId,
        user: &UserId,
    ) -> Result<(), ApiError> {
        let path = format!("/_synapse/admin/v1/join/{}", encode(room.as_str()));
        let body = json!({ "user_id": user.as_str() });
        self.change_room(token, Method::POST, &path, &body).await
    }

    /// Starts removing events before `before`, in milliseconds since 1970.
    /// Returns the ID of the task that does it.
    pub async fn purge_history(
        &self,
        token: &Secret,
        room: &RoomId,
        before: u64,
        delete_local_events: bool,
    ) -> Result<String, ApiError> {
        let path = format!("/_synapse/admin/v1/purge_history/{}", encode(room.as_str()));
        let body = json!({
            "purge_up_to_ts": before,
            "delete_local_events": delete_local_events,
        });
        let answer: Purge = self.change(token, Method::POST, &path, Some(&body)).await?;
        Ok(answer.purge_id)
    }

    /// Leaves only the latest forward extremity, and returns how many were
    /// removed.
    pub async fn collapse_extremities(
        &self,
        token: &Secret,
        room: &RoomId,
    ) -> Result<u64, ApiError> {
        let path = format!("{}/forward_extremities", path(room));
        let answer: Collapsed = self.change(token, Method::DELETE, &path, None).await?;
        Ok(answer.deleted)
    }

    /// Adds a room to the room directory or removes it. This uses the rights of
    /// the user in the room, not those of a server administrator.
    pub async fn set_published(
        &self,
        token: &Secret,
        room: &RoomId,
        publish: bool,
    ) -> Result<(), ApiError> {
        let path = format!(
            "/_matrix/client/v3/directory/list/room/{}",
            encode(room.as_str())
        );
        let visibility = if publish { "public" } else { "private" };
        let body = json!({ "visibility": visibility });
        self.change_room(token, Method::PUT, &path, &body).await
    }
}
