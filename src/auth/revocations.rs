//! Revoking the access tokens of logins that ended.
//!
//! A token that cannot be revoked at once stays valid at the homeserver, so it
//! is kept, in memory only, and tried again.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};

use tracing::{info, warn};

use super::sessions::Login;
use crate::tuwunel::{ApiError, Client, Secret};

/// Most tokens that are kept for another try.
const MAX_PENDING: usize = 1000;

struct Pending {
    user_id: String,
    token: Secret,
}

/// The tokens that are still to be revoked.
#[derive(Default)]
pub struct Revocations {
    /// The longest waiting first.
    pending: Mutex<VecDeque<Pending>>,
}

impl Revocations {
    fn pending(&self) -> MutexGuard<'_, VecDeque<Pending>> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends a login at the homeserver, if the token was obtained by this
    /// service.
    ///
    /// Returns the error for telling the user; it is logged here already.
    pub async fn end(&self, client: &Client, login: &Login) -> Result<(), ApiError> {
        if !login.is_own_token() {
            return Ok(());
        }
        self.revoke(client, login.user_id(), login.token()).await
    }

    /// Revokes a token that this service obtained. If that fails, it is kept
    /// for [`Self::retry`].
    pub(super) async fn revoke(
        &self,
        client: &Client,
        user_id: &str,
        token: &Secret,
    ) -> Result<(), ApiError> {
        let result = attempt(client, user_id, token).await;
        if result.is_err() {
            self.keep(Pending {
                user_id: user_id.to_owned(),
                token: token.clone(),
            });
        }
        result
    }

    fn keep(&self, token: Pending) {
        let mut pending = self.pending();
        if pending.len() >= MAX_PENDING
            && let Some(oldest) = pending.pop_front()
        {
            warn!(
                user_id = oldest.user_id,
                "too many tokens to revoke, giving up on the oldest"
            );
        }
        pending.push_back(token);
    }

    /// Tries again what failed before. To be called regularly.
    pub async fn retry(&self, client: &Client) {
        let mut waiting = std::mem::take(&mut *self.pending());
        while let Some(next) = waiting.pop_front() {
            let Err(error) = attempt(client, &next.user_id, &next.token).await else {
                continue;
            };
            // Without an answer, the others would only wait for theirs too.
            if !matches!(error, ApiError::Refused { .. }) {
                waiting.into_iter().for_each(|token| self.keep(token));
                self.keep(next);
                return;
            }
            self.keep(next);
        }
    }
}

async fn attempt(client: &Client, user_id: &str, token: &Secret) -> Result<(), ApiError> {
    match client.logout(token).await {
        Ok(()) => info!(user_id, "access token revoked"),
        Err(error) if error.is_unknown_token() => info!(user_id, "access token already invalid"),
        Err(error) => {
            warn!(user_id, %error, "cannot revoke the access token");
            return Err(error);
        }
    }
    Ok(())
}
