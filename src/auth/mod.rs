//! Who may use the interface: login, administrator check and sessions.

pub mod limit;
pub mod revocations;
pub mod sessions;
pub mod tickets;

use crate::tuwunel::session::NewLogin;
use crate::tuwunel::{ApiError, Client, Secret};
use revocations::Revocations;
use sessions::Login;

/// Why a login was refused.
#[derive(Debug, thiserror::Error)]
pub enum LoginError {
    /// The homeserver refused the credentials or could not be asked.
    #[error(transparent)]
    Api(#[from] ApiError),
    /// The credentials are valid, but not those of an administrator.
    #[error("the user is not an administrator of this homeserver")]
    NotAdmin,
}

/// Logs in with a password. The new token is revoked if the user is not an
/// administrator.
pub async fn with_password(
    client: &Client,
    revocations: &Revocations,
    user: &str,
    password: &Secret,
) -> Result<Login, LoginError> {
    let new = client.login(user, password).await?;
    keep_if_admin(client, revocations, new).await
}

/// Logs in with the token that single sign-on returned. The new token is
/// revoked if the user is not an administrator.
pub async fn with_login_token(
    client: &Client,
    revocations: &Revocations,
    token: &Secret,
) -> Result<Login, LoginError> {
    let new = client.login_with_login_token(token).await?;
    keep_if_admin(client, revocations, new).await
}

async fn keep_if_admin(
    client: &Client,
    revocations: &Revocations,
    new: NewLogin,
) -> Result<Login, LoginError> {
    let NewLogin {
        user_id,
        access_token,
    } = new;
    match check_admin(client, &access_token).await {
        Ok(()) => Ok(Login::new(user_id, access_token, true)),
        Err(error) => {
            // A failure is logged and tried again; the refusal is what matters
            // to the user.
            let _ = revocations.revoke(client, &user_id, &access_token).await;
            Err(error)
        }
    }
}

/// Uses an existing token, which is never revoked, as something else may use
/// it too.
pub async fn with_token(client: &Client, token: Secret) -> Result<Login, LoginError> {
    let user_id = client.whoami(&token).await?;
    check_admin(client, &token).await?;
    Ok(Login::new(user_id, token, false))
}

async fn check_admin(client: &Client, token: &Secret) -> Result<(), LoginError> {
    match client.active_tasks(token).await {
        Ok(_) => Ok(()),
        Err(error) if error.has_code("M_FORBIDDEN") => Err(LoginError::NotAdmin),
        Err(error) => Err(error.into()),
    }
}
