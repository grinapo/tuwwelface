//! HTTP client for the homeserver.
//!
//! This is the only module that knows the homeserver's addresses and JSON. Its
//! answers are treated as untrusted: they are limited in size, and unknown or
//! missing optional fields are tolerated.

pub mod directory;
pub mod event;
pub mod federation;
pub mod id;
pub mod media;
pub mod observe;
pub mod registration;
pub mod room;
pub mod room_actions;
pub mod server;
pub mod server_actions;
pub mod session;
pub mod user;
pub mod user_actions;

use std::fmt;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use reqwest::redirect::Policy;
use reqwest::{Method, Request, RequestBuilder, StatusCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tracing::{debug, warn};
use zeroize::Zeroizing;

use crate::config::Homeserver;
use crate::text::visible;

/// Limit that no list reaches: the largest integer the homeserver accepts.
pub const NO_LIMIT: u64 = (1 << 53) - 1;
/// Largest accepted answer.
const MAX_ANSWER: usize = 32 * 1024 * 1024;
/// Longest error text taken over from the homeserver, in characters.
const MAX_MESSAGE: usize = 500;
/// Requests that take longer are logged as a warning.
const SLOW: Duration = Duration::from_secs(5);
/// Limit for requests during which the user sees no progress, such as login.
const SHORT_TIMEOUT: Duration = Duration::from_secs(10);

/// A password or access token. It is cleared from memory when dropped, and
/// never shown in debug output.
#[derive(Clone, Deserialize)]
#[serde(from = "String")]
pub struct Secret(Zeroizing<String>);

impl Secret {
    /// The secret itself, for sending it to the homeserver.
    fn expose(&self) -> &str {
        &self.0
    }

    /// Whether nothing was entered.
    pub fn is_empty(&self) -> bool {
        self.0.trim().is_empty()
    }

    /// The same secret without surrounding white space, which is easily copied
    /// along with a token.
    pub fn trimmed(&self) -> Self {
        Self::from(self.0.trim().to_owned())
    }
}

impl From<String> for Secret {
    fn from(text: String) -> Self {
        Self(Zeroizing::new(text))
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[secret]")
    }
}

/// Why a request to the homeserver failed.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// Nothing was sent, because there is no connection.
    #[error("the homeserver cannot be reached: {0}")]
    Unreachable(String),
    /// The connection failed after the request may have been sent.
    #[error("the connection to the homeserver was lost: {0}")]
    Disconnected(String),
    /// No complete answer in time.
    #[error("no answer within {} s", .0.as_secs())]
    Timeout(Duration),
    /// An error answer in the format of the Matrix specification.
    #[error("HTTP {status}, {code}: {message}")]
    Refused {
        /// HTTP status.
        status: StatusCode,
        /// Matrix error code, such as `M_FORBIDDEN`.
        code: String,
        /// Explanation given by the homeserver.
        message: String,
    },
    /// An answer that does not follow the specification.
    #[error("unexpected answer, HTTP {status}: {detail}")]
    Unexpected {
        /// HTTP status.
        status: StatusCode,
        /// What is wrong with the answer.
        detail: String,
    },
}

impl ApiError {
    /// Whether the homeserver answered with this Matrix error code.
    pub fn has_code(&self, expected: &str) -> bool {
        matches!(self, Self::Refused { code, .. } if code == expected)
    }

    /// The same error without the homeserver's explanation, for requests about
    /// secrets that the explanation could repeat.
    pub fn without_message(self) -> Self {
        match self {
            Self::Refused { status, code, .. } => Self::Refused {
                status,
                code,
                message: "(explanation withheld, as it may contain the token)".to_owned(),
            },
            other => other,
        }
    }

    /// Whether the access token is no longer valid.
    pub fn is_unknown_token(&self) -> bool {
        self.has_code("M_UNKNOWN_TOKEN")
    }

    /// Whether a change may have been made although its request failed with
    /// this error. It is `false` only if it surely was not.
    pub fn may_have_been_done(&self) -> bool {
        match self {
            Self::Timeout(_) | Self::Disconnected(_) => true,
            // A success with an unusable body, or an error that a proxy made up
            // while the homeserver was still busy.
            Self::Unexpected { status, .. } => status.is_success() || status.is_server_error(),
            Self::Unreachable(_) | Self::Refused { .. } => false,
        }
    }

    fn from_transport(error: reqwest::Error, timeout: Duration) -> Self {
        // A connection that was not established in time is a timeout too, so
        // this is asked first.
        let sent = !error.is_connect() && !error.is_builder();
        if sent && error.is_timeout() {
            return Self::Timeout(timeout);
        }
        // The innermost error names the cause, such as "connection refused".
        let error = error.without_url();
        let mut cause: &dyn std::error::Error = &error;
        while let Some(source) = cause.source() {
            cause = source;
        }
        let cause = cause.to_string();
        if sent {
            Self::Disconnected(cause)
        } else {
            Self::Unreachable(cause)
        }
    }
}

/// A decoded answer and the number of bytes received for it.
#[derive(Debug)]
pub struct Answer<T> {
    /// The decoded answer.
    pub value: T,
    /// Size as received.
    pub size: usize,
}

impl<T> Answer<T> {
    fn map<U>(self, change: impl FnOnce(T) -> U) -> Answer<U> {
        Answer {
            value: change(self.value),
            size: self.size,
        }
    }
}

/// Connection to the configured homeserver.
pub struct Client {
    http: reqwest::Client,
    base: String,
    timeout: Duration,
}

impl Client {
    /// Prepares the client. Does not connect yet.
    pub fn new(config: &Homeserver) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("tuwwelface/", env!("CARGO_PKG_VERSION")))
            .redirect(Policy::none())
            .no_proxy()
            // Ends before the time limit of a request, so that a failed
            // connection is not taken for a request without an answer.
            .connect_timeout(SHORT_TIMEOUT.min(config.timeout.mul_f32(0.9)))
            .build()
            .context("cannot create the HTTP client")?;
        Ok(Self {
            http,
            base: config.url.to_string(),
            timeout: config.timeout,
        })
    }

    fn short_timeout(&self) -> Duration {
        self.timeout.min(SHORT_TIMEOUT)
    }

    /// Starts a request. `path` must be a constant or built from validated and
    /// encoded parts.
    fn request(&self, method: Method, path: &str, token: Option<&Secret>) -> RequestBuilder {
        let request = self.http.request(method, format!("{}{path}", self.base));
        match token {
            Some(token) => request.bearer_auth(token.expose()),
            None => request,
        }
    }

    /// Reads something on behalf of a user.
    async fn get<T: DeserializeOwned>(
        &self,
        token: &Secret,
        path: &str,
    ) -> Result<Answer<T>, ApiError> {
        let request = self.request(Method::GET, path, Some(token));
        self.send_measured(request, self.timeout).await
    }

    /// Changes something on behalf of a user and returns the answer.
    async fn change<T: DeserializeOwned>(
        &self,
        token: &Secret,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<T, ApiError> {
        let mut request = self.request(method, path, Some(token));
        if let Some(body) = body {
            request = request.json(body);
        }
        self.send(request, self.timeout).await
    }

    /// Sends a request and reads the answer as JSON.
    async fn send<T: DeserializeOwned>(
        &self,
        request: RequestBuilder,
        timeout: Duration,
    ) -> Result<T, ApiError> {
        let answer = self.send_measured(request, timeout).await?;
        Ok(answer.value)
    }

    /// Like [`Self::send`], and also tells the size of the answer.
    async fn send_measured<T: DeserializeOwned>(
        &self,
        request: RequestBuilder,
        timeout: Duration,
    ) -> Result<Answer<T>, ApiError> {
        let (status, body) = self.receive(request, timeout, MAX_ANSWER).await?;
        let started = Instant::now();
        let decoded = serde_json::from_slice(&body);
        observe::answer(&body, started.elapsed());
        let value = decoded.map_err(|error| ApiError::Unexpected {
            status,
            // The error text can quote values, so only its place is used.
            detail: format!(
                "invalid JSON or missing fields at line {}, column {}",
                error.line(),
                error.column()
            ),
        })?;
        Ok(Answer {
            value,
            size: body.len(),
        })
    }

    /// Sends a request and returns status and content of a successful answer of
    /// at most `max_size` bytes. Each request is logged.
    async fn receive(
        &self,
        request: RequestBuilder,
        timeout: Duration,
        max_size: usize,
    ) -> Result<(StatusCode, Zeroizing<Vec<u8>>), ApiError> {
        let transport = |error| ApiError::from_transport(error, timeout);
        let request = request.timeout(timeout).build().map_err(transport)?;
        let method = request.method().clone();
        let path = logged_path(request.url().path()).to_owned();
        let started = Instant::now();
        let result = self.exchange(request, timeout, max_size).await;
        log_request(&method, &path, started.elapsed(), &result);
        result
    }

    async fn exchange(
        &self,
        request: Request,
        timeout: Duration,
        max_size: usize,
    ) -> Result<(StatusCode, Zeroizing<Vec<u8>>), ApiError> {
        let transport = |error| ApiError::from_transport(error, timeout);
        let mut response = self.http.execute(request).await.map_err(transport)?;
        let status = response.status();
        // Login answers contain a token, so the buffer is cleared after use.
        let mut body = Zeroizing::new(Vec::new());
        while let Some(chunk) = response.chunk().await.map_err(transport)? {
            if body.len() + chunk.len() > max_size {
                return Err(ApiError::Unexpected {
                    status,
                    detail: format!("larger than {max_size} bytes"),
                });
            }
            body.extend_from_slice(&chunk);
        }
        if status.is_success() {
            return Ok((status, body));
        }
        Err(refusal(status, &body))
    }
}

/// The path of a request as it may be logged: one about a registration token
/// contains the token.
fn logged_path(path: &str) -> &str {
    match path.strip_prefix("/_synapse/admin/v1/registration_tokens/") {
        Some(rest) if rest != "new" => "/_synapse/admin/v1/registration_tokens/[token]",
        _ => path,
    }
}

/// Logs what became of a request, without its query, which can hold what a
/// user searched for.
fn log_request(
    method: &Method,
    path: &str,
    elapsed: Duration,
    result: &Result<(StatusCode, Zeroizing<Vec<u8>>), ApiError>,
) {
    let ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
    let (status, bytes, error) = match result {
        Ok((status, body)) => (Some(status.as_u16()), Some(body.len()), None),
        Err(ApiError::Refused { status, .. } | ApiError::Unexpected { status, .. }) => {
            (Some(status.as_u16()), None, result.as_ref().err())
        }
        Err(error) => (None, None, Some(error)),
    };
    let error = error.map(ApiError::to_string);
    if elapsed > SLOW {
        warn!(%method, path, status, bytes, ms, error, "the homeserver was slow");
    } else {
        debug!(%method, path, status, bytes, ms, error, "request to the homeserver");
    }
}

/// The error that an unsuccessful answer stands for.
fn refusal(status: StatusCode, body: &[u8]) -> ApiError {
    // The texts are chosen by the homeserver, and can quote users. They are
    // logged and shown, so they must not contain control characters.
    let text = |text: String| visible(&text.chars().take(MAX_MESSAGE).collect::<String>());
    match serde_json::from_slice::<MatrixError>(body) {
        Ok(error) => ApiError::Refused {
            status,
            code: text(error.errcode),
            message: text(error.error),
        },
        Err(_) => ApiError::Unexpected {
            status,
            detail: "not a Matrix error message".to_owned(),
        },
    }
}

#[derive(Deserialize)]
struct MatrixError {
    errcode: String,
    #[serde(default)]
    error: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_not_printed() {
        let secret = Secret::from(" hunter2 ".to_owned());
        assert_eq!(format!("{secret:?}"), "[secret]");
        assert_eq!(secret.trimmed().expose(), "hunter2");
        assert!(Secret::from(" \n".to_owned()).is_empty());
    }

    #[test]
    fn texts_of_the_homeserver_cannot_forge_log_lines() {
        let body = br#"{"errcode":"M\n_X","error":"a\r\nWARN forged\u001b[2J"}"#;
        let error = refusal(StatusCode::FORBIDDEN, body);
        assert_eq!(
            error.to_string(),
            "HTTP 403 Forbidden, M[U+000A]_X: a[U+000D][U+000A]WARN forged[U+001B][2J"
        );
    }

    #[test]
    fn registration_tokens_are_not_logged() {
        let tokens = "/_synapse/admin/v1/registration_tokens";
        let masked = logged_path("/_synapse/admin/v1/registration_tokens/secret");
        assert_eq!(masked, format!("{tokens}/[token]"));
        for path in [tokens.to_owned(), format!("{tokens}/new")] {
            assert_eq!(logged_path(&path), path);
        }
    }

    #[test]
    fn only_some_errors_leave_the_outcome_open() {
        let unexpected = |status| ApiError::Unexpected {
            status,
            detail: String::new(),
        };
        for open in [
            ApiError::Timeout(Duration::from_secs(1)),
            ApiError::Disconnected(String::new()),
            unexpected(StatusCode::OK),
            unexpected(StatusCode::GATEWAY_TIMEOUT),
        ] {
            assert!(open.may_have_been_done(), "{open}");
        }
        for closed in [
            ApiError::Unreachable(String::new()),
            unexpected(StatusCode::NOT_FOUND),
            unexpected(StatusCode::FOUND),
            ApiError::Refused {
                status: StatusCode::INTERNAL_SERVER_ERROR,
                code: "M_UNKNOWN".to_owned(),
                message: String::new(),
            },
        ] {
            assert!(!closed.may_have_been_done(), "{closed}");
        }
    }
}
