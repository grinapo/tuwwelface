//! Turns errors into HTML.

use askama::Template;
use axum::http::StatusCode;
use axum::response::Response;
use time::OffsetDateTime;
use tracing::error;

use super::page::{self, PageContext, PageInfo};
use crate::tuwunel::ApiError;
use crate::view::ProblemView;
use crate::view::format::clock;

/// Something that went wrong, described for the user.
///
/// The texts are shown to an administrator and may be technical, but must not
/// contain secrets.
#[derive(Debug)]
pub struct Problem {
    /// Short description, used as heading.
    pub summary: String,
    /// What exactly happened.
    pub detail: String,
    /// What the user can do about it.
    pub advice: String,
    /// Address and label of a link that helps.
    pub link: Option<(String, String)>,
}

impl Problem {
    /// Describes a failed request to the homeserver.
    pub(super) fn from_api(attempted: &str, error: &ApiError) -> Self {
        let (summary, advice) = match error {
            ApiError::Unreachable(_) => (
                "Homeserver not reachable",
                "Check that the homeserver is running, and homeserver.url in the configuration.",
            ),
            ApiError::Disconnected(_) => (
                "Connection to the homeserver lost",
                "Check the logs of the homeserver and of a proxy before it. Try again.",
            ),
            ApiError::Timeout(_) => (
                "Homeserver did not answer in time",
                "The homeserver may still be working on it. Try again later.",
            ),
            ApiError::Unexpected { .. } => (
                "Unexpected answer",
                "Check that homeserver.url leads to a tuwunel server of a supported version.",
            ),
            ApiError::Refused { status, code, .. } => match (status.as_u16(), code.as_str()) {
                (_, "M_UNRECOGNIZED") => (
                    "Not offered by this server",
                    "The server's version or configuration does not include this function.",
                ),
                (_, "M_UNKNOWN_TOKEN") => (
                    "Access token not valid",
                    "The token is unknown or has expired. Use another one.",
                ),
                (429, _) | (_, "M_LIMIT_EXCEEDED") => (
                    "Too many requests",
                    "The homeserver limits requests. Wait, then try again.",
                ),
                (404, _) => ("Not found", "It may have been deleted in the meantime."),
                _ => (
                    "Refused by the homeserver",
                    "See the message of the homeserver.",
                ),
            },
        };
        Self {
            summary: summary.to_owned(),
            detail: format!("{attempted} failed: {error}"),
            advice: advice.to_owned(),
            link: None,
        }
    }

    /// A change that may or may not have been made.
    pub(super) fn outcome_unknown(change: &str, error: &ApiError) -> Self {
        Self {
            summary: "Outcome unknown".to_owned(),
            detail: format!("{change}: {error}."),
            advice: "The change may have been made, or may still be in progress. Check before \
                     you repeat it."
                .to_owned(),
            link: None,
        }
    }

    /// The homeserver no longer accepts the access token of this session.
    /// `address` is the page to return to.
    pub(super) fn session_ended(address: &str) -> Self {
        Self {
            summary: "Session ended".to_owned(),
            detail: "The homeserver no longer accepts the access token of this session \
                     (M_UNKNOWN_TOKEN)."
                .to_owned(),
            advice: "Log in again to continue on this page.".to_owned(),
            link: Some((address.to_owned(), "Log in".to_owned())),
        }
    }

    /// A fault of this program. The cause is only logged.
    pub(super) fn internal() -> Self {
        Self {
            summary: "Internal error".to_owned(),
            detail: "The page could not be rendered.".to_owned(),
            advice: "See the log of tuwwelface.".to_owned(),
            link: None,
        }
    }

    /// Renders the problem as a part of a page.
    pub fn to_html(&self, time: OffsetDateTime) -> String {
        let view = ProblemView {
            summary: &self.summary,
            detail: &self.detail,
            advice: &self.advice,
            link: self.link.as_ref(),
            time: &clock(time),
        };
        view.render().unwrap_or_else(|error| {
            error!(%error, "cannot render an error message");
            "<p>Internal error: the error message could not be rendered.</p>".to_owned()
        })
    }
}

/// Errors that replace the whole page.
#[derive(Debug, thiserror::Error)]
pub(super) enum WebError {
    #[error("Page not found")]
    NotFound,
    #[error("Method not allowed")]
    MethodNotAllowed,
    #[error("Request refused")]
    CrossSite,
    #[error("Invalid input")]
    InvalidInput(String),
    #[error("Session failed")]
    Session,
    #[error("Internal error")]
    Internal(#[from] askama::Error),
}

impl WebError {
    fn status(&self) -> StatusCode {
        match self {
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED,
            Self::CrossSite => StatusCode::FORBIDDEN,
            Self::InvalidInput(_) => StatusCode::BAD_REQUEST,
            Self::Session | Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    fn explain(&self) -> (String, &'static str) {
        match self {
            Self::NotFound => (
                "tuwwelface has no page at this address.".to_owned(),
                "Check the address, or choose a section from the menu.",
            ),
            Self::MethodNotAllowed => (
                "This address does not support the request method that was used.".to_owned(),
                "Go back and use the links and buttons of the page.",
            ),
            Self::CrossSite => (
                "The request did not come from a page of this service. Nothing was changed."
                    .to_owned(),
                "If you pressed a button here, check that the address in the browser is the \
                 same as public_url in the configuration.",
            ),
            Self::InvalidInput(detail) => (
                format!("{detail} Nothing was changed."),
                "Go back, reload the page and try again.",
            ),
            Self::Session => (
                "The session could not be created, so you are not logged in.".to_owned(),
                "See the log of tuwwelface.",
            ),
            Self::Internal(_) => (
                "The page could not be rendered.".to_owned(),
                "See the log of tuwwelface.",
            ),
        }
    }

    /// Renders the error as a complete page with the matching status.
    pub(super) fn into_page(self, context: &PageContext) -> Response {
        if let Self::Internal(error) = &self {
            error!(%error, "cannot render a page");
        }
        let status = self.status();
        let (detail, advice) = self.explain();
        let problem = Problem {
            summary: self.to_string(),
            detail: format!("{detail} (HTTP status {status})"),
            advice: advice.to_owned(),
            link: None,
        };
        let info = PageInfo {
            title: vec![problem.summary.clone()],
            section: None,
            intro: String::new(),
        };
        page::complete(context, &info, status, &problem.to_html(context.time()))
    }
}

/// Answers requests for unknown addresses.
pub(super) async fn not_found(context: PageContext) -> Response {
    WebError::NotFound.into_page(&context)
}

/// Answers requests with an unsupported method.
pub(super) async fn method_not_allowed(context: PageContext) -> Response {
    WebError::MethodNotAllowed.into_page(&context)
}
