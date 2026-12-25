//! User accounts: list, details and everything that belongs to one user.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use super::id::{UserId, encode};
use super::{Answer, ApiError, Client, Secret};

/// Which part of the user list is asked for.
///
/// The homeserver can sort only by user ID.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserQuery {
    /// Text to look for, without regard to case. If it starts with "@", it is
    /// compared with the full ID, otherwise with the name before the colon and
    /// with the display name.
    pub search: String,
    /// Only administrators, or only others.
    pub admins: Option<bool>,
    /// Only deactivated users, or only others.
    pub deactivated: Option<bool>,
    /// From Z to A.
    pub descending: bool,
    /// Number of users to skip.
    pub from: u64,
    /// Largest number of users to return.
    pub limit: u64,
}

/// A part of the user list.
#[derive(Debug, Deserialize)]
pub struct UserList {
    /// The users of this part.
    pub users: Vec<UserEntry>,
    /// Number of users in all parts.
    pub total: u64,
}

/// A user as shown in the list.
#[derive(Debug, Deserialize)]
pub struct UserEntry {
    /// Full user ID.
    pub name: String,
    /// Display name.
    pub displayname: Option<String>,
    /// Administrator of the homeserver.
    #[serde(default)]
    pub admin: bool,
    /// The account was closed.
    #[serde(default)]
    pub deactivated: bool,
    /// The user cannot do anything until unlocked.
    #[serde(default)]
    pub locked: bool,
    /// The user's data was erased.
    #[serde(default)]
    pub erased: bool,
    /// Last activity of any device, in milliseconds since 1970.
    pub last_seen_ts: Option<u64>,
}

/// Everything known about an account. States that are missing in the answer
/// stay unknown, instead of being taken for "no".
#[derive(Debug, Deserialize)]
pub struct UserDetails {
    /// Full user ID.
    pub name: String,
    /// Display name.
    pub displayname: Option<String>,
    /// Address of the picture, `mxc://server/id`.
    pub avatar_url: Option<String>,
    /// Administrator of the homeserver.
    pub admin: Option<bool>,
    /// The account was closed.
    pub deactivated: Option<bool>,
    /// The user cannot do anything until unlocked.
    pub locked: Option<bool>,
    /// The user can read, but not write.
    pub suspended: Option<bool>,
    /// The user's data was erased.
    pub erased: Option<bool>,
    /// Time of creation in seconds since 1970. tuwunel does not know it and
    /// returns 0.
    pub creation_ts: Option<u64>,
    /// Last activity of any device, in milliseconds since 1970.
    pub last_seen_ts: Option<u64>,
    /// E-mail addresses and telephone numbers.
    #[serde(default)]
    pub threepids: Vec<ThirdPartyId>,
}

/// An e-mail address or telephone number of a user.
#[derive(Debug, Deserialize)]
pub struct ThirdPartyId {
    /// Kind, such as `email`.
    pub medium: String,
    /// The address or number.
    pub address: String,
    /// When it was confirmed, in milliseconds since 1970.
    pub validated_at: Option<u64>,
    /// When it was added, in milliseconds since 1970.
    pub added_at: Option<u64>,
}

/// Latest connection of one device. The homeserver does not tell which one.
#[derive(Debug, Deserialize)]
pub struct Connection {
    /// IP address.
    pub ip: Option<String>,
    /// Time in milliseconds since 1970.
    pub last_seen: Option<u64>,
}

/// A logged in device.
#[derive(Debug, Deserialize)]
pub struct Device {
    /// ID of the device.
    pub device_id: String,
    /// Name given by the user or the program.
    pub display_name: Option<String>,
    /// Address of the latest connection.
    pub last_seen_ip: Option<String>,
    /// Time of the latest connection, in milliseconds since 1970.
    pub last_seen_ts: Option<u64>,
    /// Not a real device, but a store for keys while the user is offline.
    #[serde(default)]
    pub dehydrated: Option<bool>,
}

/// A target for push notifications.
#[derive(Debug, Deserialize)]
pub struct Pusher {
    /// Kind, such as `http` or `email`.
    pub kind: String,
    /// ID of the program.
    pub app_id: String,
    /// Identifies the pusher within the program.
    pub pushkey: String,
    /// Name of the program.
    #[serde(default)]
    pub app_display_name: String,
    /// Name of the device.
    #[serde(default)]
    pub device_display_name: String,
    /// Device that registered the pusher.
    pub device_id: Option<String>,
    /// Language of the notifications.
    pub lang: Option<String>,
    /// Further settings, such as the address of the push service.
    #[serde(default)]
    pub data: Option<Value>,
}

/// What to sort media by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaColumn {
    /// Media ID.
    Id,
    /// File name.
    Name,
    /// Content type.
    Type,
    /// Size of the file.
    Size,
    /// Time of the upload.
    Uploaded,
}

/// Which part of a user's media is asked for.
#[derive(Clone, Copy, Debug)]
pub struct MediaQuery {
    /// Column, and whether to sort descending. By default the latest upload
    /// comes first.
    pub sort: Option<(MediaColumn, bool)>,
    /// Number of files to skip.
    pub from: u64,
    /// Largest number of files to return.
    pub limit: u64,
}

/// A part of the files uploaded by a user.
#[derive(Debug, Deserialize)]
pub struct MediaList {
    /// The files of this part.
    pub media: Vec<MediaEntry>,
    /// Number of files in all parts.
    pub total: u64,
}

/// An uploaded file.
#[derive(Debug, Deserialize)]
pub struct MediaEntry {
    /// ID on the user's server.
    pub media_id: String,
    /// Content type given at the upload. Empty if unknown.
    #[serde(default)]
    pub media_type: String,
    /// Size in bytes.
    pub media_length: Option<u64>,
    /// File name given at the upload. Empty if unknown.
    #[serde(default)]
    pub upload_name: String,
    /// Time of the upload, in milliseconds since 1970.
    pub created_ts: Option<u64>,
}

/// Settings that programs store for a user: type and content.
pub type Settings = BTreeMap<String, Value>;

/// All account data of a user.
#[derive(Debug, Deserialize)]
pub struct AccountData {
    /// Data that does not belong to a room.
    #[serde(default)]
    pub global: Settings,
    /// Data by room ID.
    #[serde(default)]
    pub rooms: BTreeMap<String, Settings>,
}

#[derive(Deserialize)]
struct JoinedRooms {
    joined_rooms: Vec<String>,
}

#[derive(Deserialize)]
struct Memberships {
    memberships: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct Devices {
    devices: Vec<Device>,
}

#[derive(Deserialize)]
struct Pushers {
    pushers: Vec<Pusher>,
}

#[derive(Deserialize)]
struct AccountDataAnswer {
    account_data: AccountData,
}

#[derive(Deserialize)]
struct WhoIs {
    #[serde(default)]
    devices: BTreeMap<String, WhoIsDevice>,
}

#[derive(Deserialize)]
struct WhoIsDevice {
    #[serde(default)]
    sessions: Vec<WhoIsSession>,
}

#[derive(Deserialize)]
struct WhoIsSession {
    #[serde(default)]
    connections: Vec<Connection>,
}

impl UserQuery {
    fn to_path(&self) -> String {
        // Locked users are missing from the list unless asked for.
        let mut path = format!(
            "/_synapse/admin/v3/users?locked=true&from={}&limit={}&dir={}",
            self.from,
            self.limit,
            if self.descending { 'b' } else { 'f' }
        );
        if !self.search.is_empty() {
            let field = if self.search.starts_with('@') {
                "user_id"
            } else {
                "name"
            };
            path += &format!("&{field}={}", encode(&self.search));
        }
        for (name, value) in [("admins", self.admins), ("deactivated", self.deactivated)] {
            if let Some(value) = value {
                path += &format!("&{name}={value}");
            }
        }
        path
    }
}

impl Client {
    /// Lists users of the homeserver.
    pub async fn users(
        &self,
        token: &Secret,
        query: &UserQuery,
    ) -> Result<Answer<UserList>, ApiError> {
        self.get(token, &query.to_path()).await
    }

    /// Returns the details of an account.
    pub async fn user(
        &self,
        token: &Secret,
        user: &UserId,
    ) -> Result<Answer<UserDetails>, ApiError> {
        let user = encode(user.as_str());
        self.get(token, &format!("/_synapse/admin/v2/users/{user}"))
            .await
    }

    /// Lists the latest connection of each device of a user.
    pub async fn connections(
        &self,
        token: &Secret,
        user: &UserId,
    ) -> Result<Answer<Vec<Connection>>, ApiError> {
        let path = format!("/_synapse/admin/v1/whois/{}", encode(user.as_str()));
        let answer: Answer<WhoIs> = self.get(token, &path).await?;
        Ok(answer.map(|whois| {
            let sessions = whois.devices.into_values().flat_map(|d| d.sessions);
            sessions.flat_map(|session| session.connections).collect()
        }))
    }

    /// Lists the devices of a user.
    pub async fn devices(
        &self,
        token: &Secret,
        user: &UserId,
    ) -> Result<Answer<Vec<Device>>, ApiError> {
        let path = format!("/_synapse/admin/v2/users/{}/devices", encode(user.as_str()));
        let answer: Answer<Devices> = self.get(token, &path).await?;
        Ok(answer.map(|devices| devices.devices))
    }

    /// Lists the IDs of the rooms a user is in.
    pub async fn joined_rooms(
        &self,
        token: &Secret,
        user: &UserId,
    ) -> Result<Answer<Vec<String>>, ApiError> {
        let user = encode(user.as_str());
        let path = format!("/_synapse/admin/v1/users/{user}/joined_rooms");
        let answer: Answer<JoinedRooms> = self.get(token, &path).await?;
        Ok(answer.map(|rooms| rooms.joined_rooms))
    }

    /// Returns the membership of a user, such as `leave` or `ban`, by room ID.
    pub async fn memberships(
        &self,
        token: &Secret,
        user: &UserId,
    ) -> Result<Answer<BTreeMap<String, String>>, ApiError> {
        let user = encode(user.as_str());
        let path = format!("/_synapse/admin/v1/users/{user}/memberships");
        let answer: Answer<Memberships> = self.get(token, &path).await?;
        Ok(answer.map(|memberships| memberships.memberships))
    }

    /// Lists files uploaded by a user.
    pub async fn user_media(
        &self,
        token: &Secret,
        user: &UserId,
        query: MediaQuery,
    ) -> Result<Answer<MediaList>, ApiError> {
        let user = encode(user.as_str());
        let MediaQuery { sort, from, limit } = query;
        let mut path = format!("/_synapse/admin/v1/users/{user}/media?from={from}&limit={limit}");
        if let Some((column, descending)) = sort {
            let column = match column {
                MediaColumn::Id => "media_id",
                MediaColumn::Name => "upload_name",
                MediaColumn::Type => "media_type",
                MediaColumn::Size => "media_length",
                MediaColumn::Uploaded => "created_ts",
            };
            let direction = if descending { 'b' } else { 'f' };
            path += &format!("&order_by={column}&dir={direction}");
        }
        self.get(token, &path).await
    }

    /// Lists the pushers of a user.
    pub async fn pushers(
        &self,
        token: &Secret,
        user: &UserId,
    ) -> Result<Answer<Vec<Pusher>>, ApiError> {
        let path = format!("/_synapse/admin/v1/users/{}/pushers", encode(user.as_str()));
        let answer: Answer<Pushers> = self.get(token, &path).await?;
        Ok(answer.map(|pushers| pushers.pushers))
    }

    /// Returns all account data of a user.
    pub async fn account_data(
        &self,
        token: &Secret,
        user: &UserId,
    ) -> Result<Answer<AccountData>, ApiError> {
        let user = encode(user.as_str());
        let path = format!("/_synapse/admin/v1/users/{user}/accountdata");
        let answer: Answer<AccountDataAnswer> = self.get(token, &path).await?;
        Ok(answer.map(|answer| answer.account_data))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_queries() {
        let mut query = UserQuery {
            limit: 100,
            ..UserQuery::default()
        };
        const START: &str = "/_synapse/admin/v3/users?locked=true";
        assert_eq!(query.to_path(), format!("{START}&from=0&limit=100&dir=f"));
        query.from = 200;
        query.descending = true;
        query.admins = Some(true);
        query.deactivated = Some(false);
        query.search = "a&admins=false".to_owned();
        let expected = "&from=200&limit=100&dir=b&name=a%26admins%3Dfalse\
                        &admins=true&deactivated=false";
        assert_eq!(query.to_path(), format!("{START}{expected}"));
        query.search = "@bob:ex".to_owned();
        assert!(query.to_path().contains("&user_id=%40bob%3Aex&"));
    }
}
