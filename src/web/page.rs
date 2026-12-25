//! Page frame and streaming.
//!
//! A page starts with everything that is known without the homeserver: title,
//! menu, bottom line and a note on what is being loaded. The content follows in
//! the same response, so the user never looks at an empty window, and no script
//! is needed.

use std::convert::Infallible;
use std::future::{Future, ready};
use std::sync::Arc;

use askama::Template;
use axum::body::Body;
use axum::extract::FromRequestParts;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, HeaderName};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use futures_util::StreamExt;
use futures_util::stream;
use time::OffsetDateTime;
use tower_sessions::Session;
use tracing::{Instrument, Span, error};

use super::App;
use super::error::Problem;
use super::{cookie, status, theme};
use crate::auth::sessions::Login;
use crate::config::ThemeName;
use crate::tuwunel::ApiError;
use crate::view::format::clock;
use crate::view::{Frame, Loading, Section};

const HTML: &str = "text/html; charset=utf-8";
const END: &str = "</main>\n</body>\n</html>\n";
/// Tells nginx to pass on the first part of a page without waiting for the
/// rest.
const X_ACCEL_BUFFERING: HeaderName = HeaderName::from_static("x-accel-buffering");

/// What pages need to know about a request.
#[derive(Clone)]
pub struct PageContext {
    app: Arc<App>,
    session: Session,
    login: Option<Arc<Login>>,
    theme: ThemeName,
    /// Path and query of this page, or the start page if the request was not a
    /// plain page view.
    address: String,
    time: OffsetDateTime,
    /// Time to show as that of the data.
    data_time: OffsetDateTime,
    wants_new_data: bool,
}

impl FromRequestParts<Arc<App>> for PageContext {
    type Rejection = <Session as FromRequestParts<Arc<App>>>::Rejection;

    async fn from_request_parts(
        parts: &mut Parts,
        app: &Arc<App>,
    ) -> Result<Self, Self::Rejection> {
        let session = Session::from_request_parts(parts, app).await?;
        let address = match parts.uri.path_and_query() {
            Some(address) if parts.method == Method::GET => address.as_str(),
            _ => "/",
        };
        let time = OffsetDateTime::now_utc();
        Ok(Self {
            app: app.clone(),
            login: app.sessions.find(&session),
            session,
            theme: chosen_theme(&parts.headers, app),
            address: address.to_owned(),
            time,
            data_time: time,
            wants_new_data: refuses_stored_data(&parts.headers),
        })
    }
}

impl PageContext {
    /// State shared by all requests.
    pub(super) fn app(&self) -> &Arc<App> {
        &self.app
    }

    /// Session of this browser.
    pub(super) fn session(&self) -> &Session {
        &self.session
    }

    /// The logged in administrator.
    pub fn login(&self) -> Option<&Arc<Login>> {
        self.login.as_ref()
    }

    /// The same request, as one for the page at `address`.
    pub(super) fn at(mut self, address: &str) -> Self {
        self.address = address.to_owned();
        self
    }

    /// Path and query of this page.
    pub(super) fn address(&self) -> &str {
        &self.address
    }

    /// Time at which the request arrived.
    pub fn time(&self) -> OffsetDateTime {
        self.time
    }

    /// Whether the browser asked for a page that does not come from a cache, as
    /// it does when the user reloads a page.
    pub(super) fn wants_new_data(&self) -> bool {
        self.wants_new_data
    }

    /// For showing data that was received earlier.
    pub(super) fn with_data_from(mut self, time: OffsetDateTime) -> Self {
        self.data_time = time;
        self
    }

    /// The same request as seen without a login, for pages shown after it has
    /// ended.
    pub(super) fn logged_out(mut self) -> Self {
        self.login = None;
        self
    }

    /// Describes a failed request to the homeserver. If the access token is no
    /// longer valid, this also ends the session.
    pub async fn problem(&self, attempted: &str, error: &ApiError) -> Problem {
        if error.is_unknown_token() && self.login.is_some() {
            self.app.sessions.end(&self.session).await;
            return Problem::session_ended(&self.address);
        }
        Problem::from_api(attempted, error)
    }
}

fn refuses_stored_data(headers: &HeaderMap) -> bool {
    headers
        .get_all(CACHE_CONTROL)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|directive| ["no-cache", "max-age=0"].contains(&directive.trim()))
}

fn chosen_theme(headers: &HeaderMap, app: &App) -> ThemeName {
    cookie::values(headers, theme::COOKIE_NAME)
        .find_map(|value| app.assets.theme(value))
        .unwrap_or(&app.config.ui.theme)
        .clone()
}

/// Identifies a page in the title and the menu.
pub struct PageInfo {
    /// Parts of the title, the most specific one first.
    pub title: Vec<String>,
    /// Menu item to mark as current.
    pub section: Option<Section>,
    /// HTML shown above the content. In a streamed page it is sent at once, so
    /// it must not need the homeserver.
    pub intro: String,
}

/// Sends a page whose content is already known.
pub fn complete(
    context: &PageContext,
    info: &PageInfo,
    status: StatusCode,
    content: &str,
) -> Response {
    match frame(context, info) {
        Ok(start) => {
            let html = format!("{start}{}{content}{END}", info.intro);
            (status, [(CONTENT_TYPE, HTML)], html).into_response()
        }
        Err(error) => frame_failure(&error),
    }
}

/// Sends the page frame at once, and the content when it becomes available.
///
/// `activity` names what is being waited for, such as "Loading room list". It
/// also appears in the status line of the user's other windows. The status is
/// always 200, because it is sent before the outcome is known; a [`Problem`] is
/// shown inside the page. `content` must limit its own duration.
pub fn streamed<F>(context: &PageContext, info: &PageInfo, activity: &str, content: F) -> Response
where
    F: Future<Output = Result<String, Problem>> + Send + 'static,
{
    let running = context
        .login()
        .map(|login| login.activity().begin(activity));
    let content = async move {
        let html = content.await;
        drop(running);
        html
    };
    streamed_unlisted(context, info, activity, content)
}

/// Like [`streamed`], for operations that list themselves as running, because
/// they go on if the page is abandoned.
pub(super) fn streamed_unlisted<F>(
    context: &PageContext,
    info: &PageInfo,
    activity: &str,
    content: F,
) -> Response
where
    F: Future<Output = Result<String, Problem>> + Send + 'static,
{
    let loading = Loading { activity }.render();
    let start = match frame(context, info).and_then(|start| Ok((start, loading?))) {
        Ok((start, loading)) => format!("{start}{}{loading}", info.intro),
        Err(error) => return frame_failure(&error),
    };
    let time = context.time;
    let rest = async move {
        let html = content
            .await
            .unwrap_or_else(|problem| problem.to_html(time));
        Ok(html + END)
    };
    // The rest is sent after the handler has returned.
    let rest = rest.instrument(Span::current());
    let body = stream::once(ready(Ok::<_, Infallible>(start))).chain(stream::once(rest));
    let headers = [(CONTENT_TYPE, HTML), (X_ACCEL_BUFFERING, "no")];
    (headers, Body::from_stream(body)).into_response()
}

/// Keeps the browser from writing a page to disk, for pages with secrets or
/// with what people wrote.
pub(super) fn not_stored(mut response: Response) -> Response {
    let value = HeaderValue::from_static("private, no-store");
    response.headers_mut().insert(CACHE_CONTROL, value);
    response
}

/// Renders the frame. Showing a page counts as activity of the user, unlike
/// the regular requests of the status line, which have no frame.
fn frame(context: &PageContext, info: &PageInfo) -> Result<String, askama::Error> {
    if let Some(login) = &context.login {
        context.app.sessions.extend(&context.session, login);
    }
    let assets = &context.app.assets;
    Frame {
        title: &info.title,
        section: info.section,
        assets: &assets.base(),
        theme: context.theme.as_str(),
        next_theme: assets.theme_after(&context.theme).as_str(),
        address: &context.address,
        updated: &clock(context.data_time),
        user: context.login().map(|login| login.user_id()),
        notices: context.login().map_or(0, |login| login.notices().count()),
        version: &super::version(),
        source_url: context.app.config.ui.source_url.as_str(),
        homeserver: &context.app.config.homeserver.public_url.to_string(),
        devtest: context.app.measurements.is_some(),
        status: status::known(context),
    }
    .render()
}

fn frame_failure(error: &askama::Error) -> Response {
    error!(%error, "cannot render the page frame");
    let text = "Internal error: the page could not be rendered. See the log of tuwwelface.";
    (StatusCode::INTERNAL_SERVER_ERROR, text).into_response()
}
