//! Changes to user accounts of this homeserver.

use reqwest::Method;
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::{Map, Value, json};

use super::id::{UserId, encode};
use super::{ApiError, Client, Secret};

/// What to change of an account. What is not given stays as it is.
#[derive(Debug, Default)]
pub struct AccountChange {
    /// New display name. Empty removes it.
    pub displayname: Option<String>,
    /// New address of the picture. Empty removes it.
    pub avatar_url: Option<String>,
    /// All e-mail addresses the account has afterwards.
    pub emails: Option<Vec<String>>,
    /// Whether the user administrates the homeserver.
    pub admin: Option<bool>,
    /// Whether the user is locked out.
    pub locked: Option<bool>,
    /// Only `false` is used, to reactivate an account.
    pub deactivated: Option<bool>,
    /// New password.
    pub password: Option<Secret>,
}

impl AccountChange {
    /// Whether nothing would change.
    pub fn is_empty(&self) -> bool {
        self.body().as_object().is_none_or(Map::is_empty)
    }

    fn body(&self) -> Value {
        let mut body = Map::new();
        let texts = [
            ("displayname", &self.displayname),
            ("avatar_url", &self.avatar_url),
        ];
        for (name, value) in texts {
            if let Some(value) = value {
                body.insert(name.to_owned(), json!(value));
            }
        }
        if let Some(emails) = &self.emails {
            let ids = emails.iter();
            let ids: Vec<_> = ids
                .map(|address| json!({ "medium": "email", "address": address }))
                .collect();
            body.insert("threepids".to_owned(), ids.into());
        }
        let flags = [
            ("admin", self.admin),
            ("locked", self.locked),
            ("deactivated", self.deactivated),
        ];
        for (name, value) in flags {
            if let Some(value) = value {
                body.insert(name.to_owned(), value.into());
            }
        }
        if let Some(password) = &self.password {
            body.insert("password".to_owned(), password.expose().into());
        }
        body.into()
    }
}

/// Start of the address of requests about one user.
fn path(version: u8, user: &UserId) -> String {
    format!("/_synapse/admin/v{version}/users/{}", encode(user.as_str()))
}

#[derive(Deserialize)]
struct Redaction {
    redact_id: String,
}

#[derive(Deserialize)]
struct Deleted {
    total: u64,
}

impl Client {
    /// Creates the account if it does not exist, and changes it otherwise.
    pub async fn put_account(
        &self,
        token: &Secret,
        user: &UserId,
        change: &AccountChange,
    ) -> Result<(), ApiError> {
        let body = change.body();
        let _: IgnoredAny = self
            .change(token, Method::PUT, &path(2, user), Some(&body))
            .await?;
        Ok(())
    }

    /// Sets a password, and optionally logs out all devices.
    pub async fn reset_password(
        &self,
        token: &Secret,
        user: &UserId,
        password: &Secret,
        logout_devices: bool,
    ) -> Result<(), ApiError> {
        let path = format!(
            "/_synapse/admin/v1/reset_password/{}",
            encode(user.as_str())
        );
        let body = json!({
            "new_password": password.expose(),
            "logout_devices": logout_devices,
        });
        let _: IgnoredAny = self.change(token, Method::POST, &path, Some(&body)).await?;
        Ok(())
    }

    /// Stops or allows the user to send anything.
    pub async fn suspend(
        &self,
        token: &Secret,
        user: &UserId,
        suspend: bool,
    ) -> Result<(), ApiError> {
        let path = format!("/_synapse/admin/v1/suspend/{}", encode(user.as_str()));
        let body = json!({ "suspend": suspend });
        let _: IgnoredAny = self.change(token, Method::PUT, &path, Some(&body)).await?;
        Ok(())
    }

    /// Deactivates an account for good, and with `erase` also removes the
    /// profile.
    pub async fn deactivate(
        &self,
        token: &Secret,
        user: &UserId,
        erase: bool,
    ) -> Result<(), ApiError> {
        let path = format!("/_synapse/admin/v1/deactivate/{}", encode(user.as_str()));
        let body = json!({ "erase": erase });
        let _: IgnoredAny = self.change(token, Method::POST, &path, Some(&body)).await?;
        Ok(())
    }

    /// Logs out the given devices.
    pub async fn delete_devices(
        &self,
        token: &Secret,
        user: &UserId,
        devices: &[String],
    ) -> Result<(), ApiError> {
        let path = format!("{}/delete_devices", path(2, user));
        let body = json!({ "devices": devices });
        let _: IgnoredAny = self.change(token, Method::POST, &path, Some(&body)).await?;
        Ok(())
    }

    /// Starts redacting what the user sent to any room, and returns the ID of
    /// the task that does it.
    pub async fn redact_events(
        &self,
        token: &Secret,
        user: &UserId,
        reason: Option<&str>,
        limit: u64,
        as_yourself: bool,
    ) -> Result<String, ApiError> {
        let path = format!("/_synapse/admin/v1/user/{}/redact", encode(user.as_str()));
        // No rooms means all rooms the user is in or banned from.
        let mut body = json!({
            "rooms": [],
            "limit": limit,
            "use_admin": as_yourself,
        });
        if let Some(reason) = reason {
            body["reason"] = reason.into();
        }
        let answer: Redaction = self.change(token, Method::POST, &path, Some(&body)).await?;
        Ok(answer.redact_id)
    }

    /// Deletes the `count` oldest files of a user, and returns how many were
    /// deleted. Files uploaded later are not affected.
    pub async fn delete_user_media(
        &self,
        token: &Secret,
        user: &UserId,
        count: u64,
    ) -> Result<u64, ApiError> {
        let path = format!(
            "{}/media?order_by=created_ts&dir=f&limit={count}",
            path(1, user)
        );
        let answer: Deleted = self.change(token, Method::DELETE, &path, None).await?;
        Ok(answer.total)
    }

    /// Lets the user set up new cross-signing keys without further proof for a
    /// short time.
    pub async fn allow_cross_signing_replacement(
        &self,
        token: &Secret,
        user: &UserId,
    ) -> Result<(), ApiError> {
        let path = format!(
            "{}/_allow_cross_signing_replacement_without_uia",
            path(1, user)
        );
        let body = json!({});
        let _: IgnoredAny = self.change(token, Method::POST, &path, Some(&body)).await?;
        Ok(())
    }

    /// Sends a message from the server to the user.
    pub async fn send_server_notice(
        &self,
        token: &Secret,
        user: &UserId,
        text: &str,
    ) -> Result<(), ApiError> {
        let path = "/_synapse/admin/v1/send_server_notice";
        let body = json!({
            "user_id": user.as_str(),
            "content": { "msgtype": "m.text", "body": text },
        });
        let _: IgnoredAny = self.change(token, Method::POST, path, Some(&body)).await?;
        Ok(())
    }
}
