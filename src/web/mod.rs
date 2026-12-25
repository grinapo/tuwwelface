//! Router and state shared by all pages.

mod actions;
mod address;
pub mod assets;
mod background;
mod cookie;
mod data;
mod devtest;
mod directory;
pub mod error;
mod federation;
mod filtered_list;
mod list;
mod login;
mod media;
mod messages;
pub mod page;
mod refresh;
mod registration;
mod request_log;
mod room_list;
mod rooms;
mod sections;
pub mod security;
mod sso;
mod status;
mod subject;
mod tasks;
mod theme;
mod thumbnails;
mod user_tabs;
mod users;
mod whole_list;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use anyhow::Result;
use axum::Router;
use axum::http::StatusCode;
use axum::middleware;
use axum::routing::{get, post};
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::timeout::TimeoutLayer;

use crate::auth::limit::LoginLimit;
use crate::auth::revocations::Revocations;
use crate::auth::sessions::Sessions;
use crate::config::Config;
use crate::measure::Measurements;
use crate::tuwunel::Client;
use crate::tuwunel::server::ServerState;
use actions::{
    create_user, federation as federation_actions, media as media_actions, media_cleanup,
};
use actions::{rooms as room_actions, tokens as token_actions, users as user_actions};
use assets::Assets;
use background::Background;
use security::SecurityHeaders;

/// Largest accepted request body. Forms are the only bodies.
const MAX_BODY: usize = 64 * 1024;
/// Limit for receiving a request and starting the response. The streamed part
/// of a page is not covered; its content sets its own limit.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// State shared by all requests.
pub struct App {
    /// The validated configuration.
    pub config: Config,
    /// The loaded asset directory.
    pub assets: Assets,
    /// Connection to the homeserver.
    pub client: Client,
    sessions: Sessions,
    login_limit: LoginLimit,
    revocations: Revocations,
    background: Background,
    /// Set if the program was started for measurements.
    measurements: Option<Measurements>,
    /// The latest answer about version and lag.
    server_state: Mutex<Option<ServerState>>,
    headers: SecurityHeaders,
}

impl App {
    /// Loads the assets and prepares everything that depends on the
    /// configuration.
    pub fn new(config: Config) -> Result<Arc<Self>> {
        Self::with_measurements(config, None)
    }

    /// Like [`Self::new`], and offers to measure the homeserver if a place for
    /// the results is given.
    pub fn with_measurements(
        config: Config,
        measurements: Option<Measurements>,
    ) -> Result<Arc<Self>> {
        let assets = Assets::load(&config.ui)?;
        let headers = SecurityHeaders::new(&config)?;
        let client = Client::new(&config.homeserver)?;
        let sessions = Sessions::new(&config);
        Ok(Arc::new(Self {
            config,
            assets,
            client,
            sessions,
            login_limit: LoginLimit::default(),
            revocations: Revocations::default(),
            background: Background::default(),
            measurements,
            server_state: Mutex::default(),
            headers,
        }))
    }

    /// Forgets expired logins and cached answers, revokes the tokens of those
    /// logins, and tries again the revocations that failed before. To be called
    /// regularly.
    pub async fn end_expired_sessions(&self) {
        self.sessions.remove_expired_answers();
        self.revocations.retry(&self.client).await;
        for login in self.sessions.remove_expired().await {
            // A failure is logged and tried again; there is nobody to tell.
            let _ = self.revocations.end(&self.client, &login).await;
        }
    }

    /// Waits for the changes, logins and logouts that are still running.
    pub async fn finish_background_work(&self) {
        self.background.finish().await;
    }

    fn server_state(&self) -> Option<ServerState> {
        let state = self.server_state.lock();
        state.unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn set_server_state(&self, new: Option<ServerState>) {
        let state = self.server_state.lock();
        *state.unwrap_or_else(PoisonError::into_inner) = new;
    }
}

/// Version of the program, with the source revision if the build provided it
/// in the environment variable `TUWWELFACE_REVISION`.
pub fn version() -> String {
    let version = env!("CARGO_PKG_VERSION");
    match option_env!("TUWWELFACE_REVISION") {
        Some(revision) => format!("{version} ({revision})"),
        None => version.to_owned(),
    }
}

/// The complete application. The server must provide the client address, see
/// [`Router::into_make_service_with_connect_info`].
pub fn router(app: Arc<App>) -> Router {
    let routes = Router::new()
        .route("/", get(sections::start))
        .route("/devtest", get(devtest::page).post(devtest::start))
        .route("/directory", get(directory::list))
        .route("/federation", get(federation::list))
        .route("/federation/{server}", get(federation::state))
        .route("/federation/{server}/rooms", get(federation::rooms))
        .route(
            "/federation/{server}/reset",
            get(federation_actions::reset).post(federation_actions::submit_reset),
        )
        .route("/media", get(media::list))
        .route("/media/find", get(media::find))
        .route("/media/cleanup/count", post(media_cleanup::count_files))
        .route("/media/selected/choose", post(media_actions::choose_files))
        .route("/media/selected", post(media_actions::submit_files))
        .route(
            "/media/cleanup",
            get(media_cleanup::clean_up).post(media_cleanup::submit_clean_up),
        )
        .route(
            "/media/purge-cache",
            get(media_actions::purge_cache).post(media_actions::submit_purge_cache),
        )
        .route(
            "/media/{server}/{id}/delete",
            get(media_actions::delete_file).post(media_actions::submit_delete_file),
        )
        .route("/media/{server}/{id}", get(media::file))
        .route("/media/{server}/{id}/thumbnail", get(thumbnails::show))
        .route("/notices", get(sections::notices))
        .route("/reports", get(sections::reports))
        .route("/rooms", get(room_list::list))
        .route("/rooms/{id}", get(rooms::overview))
        .route("/rooms/{id}/{tab}", get(rooms::tab))
        .route("/rooms/{id}/event/{event}", get(messages::event))
        .route(
            "/rooms/{id}/actions/{action}",
            get(room_actions::form).post(room_actions::submit),
        )
        .route("/tasks", get(tasks::list))
        .route("/tasks/{id}", get(tasks::task))
        .route("/tasks/{id}/state", get(tasks::state))
        .route("/tokens", get(registration::list))
        .route(
            "/tokens/new",
            get(token_actions::new_token).post(token_actions::submit_new_token),
        )
        .route("/tokens/change", post(token_actions::change_token))
        .route("/tokens/update", post(token_actions::update_token))
        .route("/tokens/delete", post(token_actions::delete_token))
        .route("/users", get(users::list))
        .route(
            "/users/new",
            get(create_user::form).post(create_user::submit),
        )
        .route("/users/{id}", get(user_tabs::account))
        .route(
            "/users/{id}/actions/{action}",
            get(user_actions::form).post(actions::user_submit::submit),
        )
        .route(
            "/users/{id}/actions/{action}/choose",
            post(user_actions::choose),
        )
        .route("/users/{id}/{tab}", get(user_tabs::tab));
    with_layers(routes, app)
}

/// Adds to `routes` what every page needs: the addresses used by the page
/// frame, error pages and all protective layers.
pub fn with_layers(routes: Router<Arc<App>>, app: Arc<App>) -> Router {
    routes
        .route("/assets/{version}/{*path}", get(assets::serve))
        .route("/theme", post(theme::change))
        .route("/login", get(login::form).post(login::submit))
        .route("/login/sso", get(sso::start))
        .route("/login/sso/return", get(sso::finish))
        .route("/logout", post(login::logout))
        .route("/refresh", post(refresh::refresh))
        .route("/status", get(status::show))
        .fallback(error::not_found)
        .method_not_allowed_fallback(error::method_not_allowed)
        .layer(middleware::from_fn_with_state(
            app.clone(),
            security::refuse_cross_site,
        ))
        .layer(app.sessions.layer())
        .layer(RequestBodyLimitLayer::new(MAX_BODY))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            REQUEST_TIMEOUT,
        ))
        .layer(middleware::from_fn_with_state(
            app.clone(),
            security::add_headers,
        ))
        .layer(middleware::from_fn(request_log::log))
        .with_state(app)
}
