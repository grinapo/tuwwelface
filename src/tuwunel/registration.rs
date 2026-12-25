//! Tokens that allow somebody to register an account.

use serde::Deserialize;

use super::{Answer, ApiError, Client, Secret};

/// A registration token. Whoever knows it can create an account, so it must not
/// appear in addresses or logs.
#[derive(Deserialize)]
pub struct RegistrationToken {
    /// The token itself.
    pub token: String,
    /// How often it can be used. Missing if there is no limit.
    pub uses_allowed: Option<u64>,
    /// How often it was used.
    pub completed: Option<u64>,
    /// End of its validity in milliseconds since 1970. Missing if there is none.
    pub expiry_time: Option<u64>,
}

/// Longest accepted registration token, in bytes.
pub const MAX_TOKEN: usize = 64;

/// A registration token as the Matrix specification allows it, which can be
/// used in an address. Tokens of the configuration of a server can be anything
/// else. Like every token it is a secret, so it cannot be printed.
pub struct RegistrationTokenId(String);

impl RegistrationTokenId {
    /// Checks the form of a token.
    pub fn new(text: &str) -> Option<Self> {
        // "." and ".." would change the path of requests about the token.
        let is_valid = !matches!(text, "" | "." | "..")
            && text.len() <= MAX_TOKEN
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._~-".contains(c));
        is_valid.then(|| Self(text.to_owned()))
    }

    /// The token itself.
    pub(super) fn as_str(&self) -> &str {
        &self.0
    }
}

impl RegistrationToken {
    /// Whether the token can be changed or deleted here.
    pub fn can_be_changed(&self) -> bool {
        RegistrationTokenId::new(&self.token).is_some()
    }
}

#[derive(Deserialize)]
struct Tokens {
    registration_tokens: Vec<RegistrationToken>,
}

impl Client {
    /// Lists the registration tokens that are still valid. The homeserver
    /// forgets the others.
    pub async fn registration_tokens(
        &self,
        token: &Secret,
    ) -> Result<Answer<Vec<RegistrationToken>>, ApiError> {
        let path = "/_synapse/admin/v1/registration_tokens";
        let answer: Answer<Tokens> = self.get(token, path).await?;
        Ok(answer.map(|answer| answer.registration_tokens))
    }
}
