//! Login, logout and identity.

use reqwest::Method;
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::json;

use super::id::encode;
use super::{ApiError, Client, Secret};

/// Login methods offered by the homeserver, as far as they matter here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginMethods {
    /// User name and password.
    pub password: bool,
    /// Single sign-on.
    pub sso: bool,
    /// Providers to choose from for single sign-on. May be empty, in which case
    /// the homeserver chooses.
    pub providers: Vec<Provider>,
}

/// A provider of single sign-on.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Provider {
    /// Identifies it in addresses.
    pub id: String,
    /// Name to show.
    #[serde(default)]
    pub name: String,
}

/// A successful login.
#[derive(Debug, Deserialize)]
pub struct NewLogin {
    /// Full ID of the user.
    pub user_id: String,
    /// Token for further requests.
    pub access_token: Secret,
}

#[derive(Deserialize)]
struct Flows {
    flows: Vec<Flow>,
}

#[derive(Deserialize)]
struct Flow {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    identity_providers: Vec<Provider>,
}

#[derive(Deserialize)]
struct WhoAmI {
    user_id: String,
}

impl Client {
    /// Asks which login methods the homeserver offers.
    pub async fn login_methods(&self) -> Result<LoginMethods, ApiError> {
        let request = self.request(Method::GET, "/_matrix/client/v3/login", None);
        let answer: Flows = self.send(request, self.short_timeout()).await?;
        let offers = |kind: &str| answer.flows.iter().any(|flow| flow.kind == kind);
        let password = offers("m.login.password");
        let sso = offers("m.login.sso");
        let providers = answer.flows.into_iter();
        Ok(LoginMethods {
            password,
            sso,
            providers: providers.flat_map(|flow| flow.identity_providers).collect(),
        })
    }

    /// Logs in with a user name or full user ID.
    pub async fn login(&self, user: &str, password: &Secret) -> Result<NewLogin, ApiError> {
        let request = self
            .request(Method::POST, "/_matrix/client/v3/login", None)
            .json(&json!({
                "type": "m.login.password",
                "identifier": { "type": "m.id.user", "user": user },
                "password": password.expose(),
                "initial_device_display_name": "tuwwelface",
            }));
        self.send(request, self.short_timeout()).await
    }

    /// Address at which a browser starts single sign-on. `homeserver` is the
    /// homeserver's address as the browser reaches it, and `back` the address
    /// to which it sends the browser with a login token.
    pub fn sso_address(homeserver: &str, provider: Option<&str>, back: &str) -> String {
        let provider = provider.map_or_else(String::new, |id| format!("/{}", encode(id)));
        format!(
            "{homeserver}/_matrix/client/v3/login/sso/redirect{provider}?redirectUrl={}",
            encode(back)
        )
    }

    /// Logs in with the token that single sign-on returned.
    pub async fn login_with_login_token(&self, token: &Secret) -> Result<NewLogin, ApiError> {
        let request = self
            .request(Method::POST, "/_matrix/client/v3/login", None)
            .json(&json!({
                "type": "m.login.token",
                "token": token.expose(),
                "initial_device_display_name": "tuwwelface",
            }));
        self.send(request, self.short_timeout()).await
    }

    /// Returns the ID of the user to whom a token belongs.
    pub async fn whoami(&self, token: &Secret) -> Result<String, ApiError> {
        let path = "/_matrix/client/v3/account/whoami";
        let request = self.request(Method::GET, path, Some(token));
        let answer: WhoAmI = self.send(request, self.short_timeout()).await?;
        Ok(answer.user_id)
    }

    /// Makes a token invalid and removes its device.
    pub async fn logout(&self, token: &Secret) -> Result<(), ApiError> {
        let request = self
            .request(Method::POST, "/_matrix/client/v3/logout", Some(token))
            .json(&json!({}));
        let _: IgnoredAny = self.send(request, self.short_timeout()).await?;
        Ok(())
    }
}
