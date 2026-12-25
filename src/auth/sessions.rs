//! The logins of all browsers, in memory only.
//!
//! The session library handles the cookie and its random ID. It keeps expired
//! entries and stores values as plain JSON, so everything of value, above all
//! the access token, is kept here instead.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use tower_sessions::cookie::SameSite;
use tower_sessions::session::Id;
use tower_sessions::{Expiry, MemoryStore, Session, SessionManagerLayer, SessionStore};
use tracing::{info, warn};

use super::tickets::Tickets;
use crate::activity::Activity;
use crate::cache::Cache;
use crate::config::Config;
use crate::notices::Notices;
use crate::tuwunel::Secret;

/// Key of the only value in the library's session. It marks the session as in
/// use; without a value the library would not keep it.
const MARK: &str = "login";

/// One logged in administrator.
pub struct Login {
    user_id: String,
    token: Secret,
    own_token: bool,
    last_activity: Mutex<Instant>,
    activity: Activity,
    cache: Cache,
    notices: Notices,
    tickets: Tickets,
}

impl Login {
    /// `own_token` tells that this service obtained the token and may revoke
    /// it.
    pub(super) fn new(user_id: String, token: Secret, own_token: bool) -> Self {
        Self {
            user_id,
            token,
            own_token,
            last_activity: Mutex::new(Instant::now()),
            activity: Activity::default(),
            cache: Cache::default(),
            notices: Notices::default(),
            tickets: Tickets::default(),
        }
    }

    /// Full ID of the user.
    pub fn user_id(&self) -> &str {
        &self.user_id
    }

    /// Name of the homeserver, which is that of its administrators.
    pub fn server(&self) -> &str {
        self.user_id
            .split_once(':')
            .map_or("", |(_, server)| server)
    }

    /// Token for requests on behalf of the user.
    pub fn token(&self) -> &Secret {
        &self.token
    }

    /// Whether this service obtained the token.
    pub fn is_own_token(&self) -> bool {
        self.own_token
    }

    /// The operations running for this login.
    pub fn activity(&self) -> &Activity {
        &self.activity
    }

    /// Recent answers of the homeserver to this user.
    pub fn cache(&self) -> &Cache {
        &self.cache
    }

    /// Marks of the forms that were shown to this login.
    pub fn tickets(&self) -> &Tickets {
        &self.tickets
    }

    /// Results of what this login changed.
    pub fn notices(&self) -> &Notices {
        &self.notices
    }

    fn last_activity(&self) -> MutexGuard<'_, Instant> {
        self.last_activity
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// All current logins.
pub struct Sessions {
    logins: Mutex<HashMap<Id, Arc<Login>>>,
    store: MemoryStore,
    lifetime: Duration,
    secure: bool,
}

impl Sessions {
    /// Starts without any login.
    pub fn new(config: &Config) -> Self {
        Self {
            logins: Mutex::default(),
            store: MemoryStore::default(),
            lifetime: config.session.lifetime,
            secure: config.public_url.is_https(),
        }
    }

    fn logins(&self) -> MutexGuard<'_, HashMap<Id, Arc<Login>>> {
        self.logins.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn expiry(&self) -> Expiry {
        // The configuration limits the lifetime to 400 days.
        let seconds = i64::try_from(self.lifetime.as_secs()).unwrap_or(0);
        Expiry::OnInactivity(time::Duration::seconds(seconds))
    }

    /// The layer that reads and sets the session cookie.
    pub fn layer(&self) -> SessionManagerLayer<MemoryStore> {
        // Browsers accept the "__Host-" prefix only for secure cookies.
        let name = if self.secure {
            "__Host-session"
        } else {
            "session"
        };
        SessionManagerLayer::new(self.store.clone())
            .with_name(name)
            .with_http_only(true)
            .with_same_site(SameSite::Lax)
            .with_secure(self.secure)
            .with_path("/")
            .with_expiry(self.expiry())
    }

    /// Binds a new login to the browser under a new session ID. The browser's
    /// previous login is to be ended with [`Self::end`] first.
    pub async fn start(&self, session: &Session, login: Arc<Login>) -> Result<()> {
        session
            .insert(MARK, true)
            .await
            .context("cannot create the session")?;
        // Ending the previous session does not change the ID. Without a new one,
        // somebody who planted or knew the old ID would share this login.
        session
            .cycle_id()
            .await
            .context("cannot create a new session ID")?;
        session.save().await.context("cannot save the session")?;
        let id = session.id().context("the new session has no ID")?;
        self.logins().insert(id, login);
        Ok(())
    }

    /// The login of this browser, unless there is none or it has expired.
    pub fn find(&self, session: &Session) -> Option<Arc<Login>> {
        let login = self.logins().get(&session.id()?).cloned()?;
        let is_expired = self.is_expired(&login);
        (!is_expired).then_some(login)
    }

    fn is_expired(&self, login: &Login) -> bool {
        login.last_activity().elapsed() >= self.lifetime
    }

    /// Restarts the lifetime, because the user did something.
    pub fn extend(&self, session: &Session, login: &Login) {
        *login.last_activity() = Instant::now();
        session.set_expiry(Some(self.expiry()));
    }

    /// Forgets the login of this browser and returns it.
    pub async fn end(&self, session: &Session) -> Option<Arc<Login>> {
        let login = session.id().and_then(|id| self.logins().remove(&id));
        if session.id().is_some()
            && let Err(error) = session.flush().await
        {
            warn!(%error, "cannot delete a session");
        }
        login
    }

    /// Frees the memory of cached answers that are too old to be used.
    pub fn remove_expired_answers(&self) {
        for login in self.logins().values() {
            login.cache.remove_expired();
        }
    }

    /// Forgets all expired logins and returns them.
    pub async fn remove_expired(&self) -> Vec<Arc<Login>> {
        let expired: Vec<_> = self
            .logins()
            .extract_if(|_, login| self.is_expired(login))
            .collect();
        for (id, login) in &expired {
            info!(user_id = login.user_id, "session expired");
            if let Err(error) = self.store.delete(id).await {
                warn!(%error, "cannot delete an expired session");
            }
        }
        expired.into_iter().map(|(_, login)| login).collect()
    }
}
