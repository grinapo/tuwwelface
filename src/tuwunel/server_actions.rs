//! Changes to stored files, connections to other servers and registration
//! tokens.

use reqwest::Method;
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::{Map, Value, json};

use super::id::{MediaId, ServerName, encode};
use super::registration::RegistrationTokenId;
use super::{ApiError, Client, Secret};

const TOKENS: &str = "/_synapse/admin/v1/registration_tokens";

/// A registration token to create.
#[derive(Default)]
pub struct NewToken {
    /// The token itself; the homeserver invents one if missing.
    pub token: Option<RegistrationTokenId>,
    /// Length of an invented token.
    pub length: Option<u64>,
    /// How often it can be used; unlimited if missing.
    pub uses_allowed: Option<u64>,
    /// End of validity in milliseconds since 1970.
    pub expiry_time: Option<u64>,
}

/// The files to delete in a clean-up.
#[derive(Debug)]
pub struct CleanUp {
    /// Only files stored before this time, in milliseconds since 1970.
    pub before: u64,
    /// Only files larger than this, in bytes.
    pub larger_than: u64,
    /// Spare pictures that are used in profiles.
    pub keep_profiles: bool,
}

#[derive(Deserialize)]
struct Total {
    total: u64,
}

#[derive(Deserialize)]
struct Purged {
    deleted: u64,
}

impl Client {
    /// Deletes one file of this homeserver.
    pub async fn delete_media(&self, token: &Secret, file: &MediaId) -> Result<(), ApiError> {
        let path = format!(
            "/_synapse/admin/v1/media/{}/{}",
            encode(file.server.as_str()),
            encode(file.id())
        );
        let _: IgnoredAny = self.change(token, Method::DELETE, &path, None).await?;
        Ok(())
    }

    /// Deletes files of this homeserver by age and size, and returns how many.
    pub async fn clean_up_media(&self, token: &Secret, files: &CleanUp) -> Result<u64, ApiError> {
        let path = format!(
            "/_synapse/admin/v1/media/delete?before_ts={}&size_gt={}&keep_profiles={}",
            files.before, files.larger_than, files.keep_profiles
        );
        let answer: Total = self.change(token, Method::POST, &path, None).await?;
        Ok(answer.total)
    }

    /// Removes copies of files of other servers that were stored before
    /// `before`, and returns how many.
    pub async fn purge_media_cache(&self, token: &Secret, before: u64) -> Result<u64, ApiError> {
        let path = format!("/_synapse/admin/v1/purge_media_cache?before_ts={before}");
        let answer: Purged = self.change(token, Method::POST, &path, None).await?;
        Ok(answer.deleted)
    }

    /// Lets the homeserver try to reach a server again at once.
    pub async fn reset_connection(
        &self,
        token: &Secret,
        server: &ServerName,
    ) -> Result<(), ApiError> {
        let path = format!(
            "/_synapse/admin/v1/federation/destinations/{}/reset_connection",
            encode(server.as_str())
        );
        let body = json!({});
        let _: IgnoredAny = self.change(token, Method::POST, &path, Some(&body)).await?;
        Ok(())
    }

    /// Creates a registration token.
    pub async fn create_token(&self, token: &Secret, new: &NewToken) -> Result<(), ApiError> {
        let mut body = Map::new();
        if let Some(value) = &new.token {
            body.insert("token".to_owned(), value.as_str().into());
        }
        let numbers = [
            ("length", new.length),
            ("uses_allowed", new.uses_allowed),
            ("expiry_time", new.expiry_time),
        ];
        for (name, value) in numbers {
            if let Some(value) = value {
                body.insert(name.to_owned(), value.into());
            }
        }
        let path = format!("{TOKENS}/new");
        let body = Value::from(body);
        let _: IgnoredAny = self.change(token, Method::POST, &path, Some(&body)).await?;
        Ok(())
    }

    /// Sets the limits of a token; a missing value removes the limit.
    pub async fn update_token(
        &self,
        token: &Secret,
        registration: &RegistrationTokenId,
        uses_allowed: Option<u64>,
        expiry_time: Option<u64>,
    ) -> Result<(), ApiError> {
        let path = format!("{TOKENS}/{}", encode(registration.as_str()));
        let body = json!({ "uses_allowed": uses_allowed, "expiry_time": expiry_time });
        let _: IgnoredAny = self.change(token, Method::PUT, &path, Some(&body)).await?;
        Ok(())
    }

    /// Makes a token invalid.
    pub async fn delete_token(
        &self,
        token: &Secret,
        registration: &RegistrationTokenId,
    ) -> Result<(), ApiError> {
        let path = format!("{TOKENS}/{}", encode(registration.as_str()));
        let _: IgnoredAny = self.change(token, Method::DELETE, &path, None).await?;
        Ok(())
    }
}
