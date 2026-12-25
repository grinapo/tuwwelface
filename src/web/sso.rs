//! Login by single sign-on.
//!
//! The browser is sent to the homeserver, which sends it back with a login
//! token. A random value in the return address and in a cookie ties the return
//! to the browser that started the login, so that nobody can be logged in with
//! someone else's token. The cookie also holds the page to go to afterwards, so
//! nothing is kept here for logins that are not finished.

use std::net::SocketAddr;

use axum::extract::rejection::QueryRejection;
use axum::extract::{ConnectInfo, Query};
use axum::http::header::{REFERRER_POLICY, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use tower_sessions::session::Id;
use tracing::{error, warn};

use super::address::local_or_start;
use super::error::{Problem, WebError};
use super::login::{self, Attempt, Failed, client_address};
use super::page::PageContext;
use super::{App, cookie};
use crate::tuwunel::{Client, Secret};
use crate::view::link;

/// Time to finish a login, in seconds.
const LIFETIME: u32 = 10 * 60;
/// Longest remembered return address, encoded; browsers limit cookies.
const MAX_RETURN: usize = 2000;
/// Longest accepted name of a provider, in bytes.
const MAX_PROVIDER: usize = 255;

/// The query of the address that starts single sign-on.
#[derive(Deserialize)]
pub(super) struct Start {
    #[serde(default)]
    return_to: String,
    idp: Option<String>,
}

/// The query with which the homeserver sends the browser back.
#[derive(Deserialize)]
pub(super) struct Return {
    state: String,
    #[serde(rename = "loginToken")]
    login_token: Secret,
}

fn is_https(app: &App) -> bool {
    app.config.public_url.is_https()
}

/// Browsers accept the "__Host-" prefix only for secure cookies. With it, no
/// other host of the domain can set the cookie.
fn cookie_name(app: &App) -> &'static str {
    if is_https(app) { "__Host-sso" } else { "sso" }
}

fn cookie(app: &App, value: &str, seconds: u32) -> String {
    let name = cookie_name(app);
    let secure = if is_https(app) { "; Secure" } else { "" };
    // "Lax", so that the cookie is sent when the homeserver sends the browser
    // back.
    format!("{name}={value}; Path=/; Max-Age={seconds}; SameSite=Lax; HttpOnly{secure}")
}

/// State and return address of the login that this browser started.
fn started(app: &App, headers: &HeaderMap) -> Option<(String, String)> {
    let value = cookie::values(headers, cookie_name(app)).next()?;
    let (state, return_to) = value.split_once('.')?;
    Some((state.to_owned(), link::decoded(return_to)?))
}

/// Sends the browser to the homeserver.
pub(super) async fn start(
    context: PageContext,
    query: Result<Query<Start>, QueryRejection>,
) -> Response {
    let Ok(Query(start)) = query else {
        return WebError::InvalidInput("The address is incomplete.".to_owned()).into_page(&context);
    };
    if start.idp.as_ref().is_some_and(|id| id.len() > MAX_PROVIDER) {
        return WebError::InvalidInput("There is no such provider.".to_owned()).into_page(&context);
    }
    let app = context.app();
    let mut return_to = link::encoded(local_or_start(&start.return_to));
    if return_to.len() > MAX_RETURN {
        return_to = link::encoded("/");
    }
    // Session IDs are random and not guessable, which is what is needed here.
    let state = Id::default().to_string();
    let back = format!("{}/login/sso/return?state={state}", app.config.public_url);
    let homeserver = app.config.homeserver.public_url.to_string();
    let address = Client::sso_address(&homeserver, start.idp.as_deref(), &back);
    let cookie = cookie(app, &format!("{state}.{return_to}"), LIFETIME);
    ([(SET_COOKIE, cookie)], Redirect::to(&address)).into_response()
}

/// Logs in with the token that the homeserver returned.
pub(super) async fn finish(
    context: PageContext,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    query: Result<Query<Return>, QueryRejection>,
) -> Response {
    // The address of this page contains the login token, which must not get
    // into the page.
    let context = context.at("/login");
    let app = context.app().clone();
    let started = started(&app, &headers);
    let mut response = match (query, started) {
        (Ok(Query(answer)), Some((state, return_to))) if answer.state == state => {
            let address = client_address(peer.ip(), &headers);
            let token = answer.login_token;
            complete(&context, address, token, &return_to).await
        }
        _ => {
            warn!("single sign-on refused: not started by this browser, or too long ago");
            let problem = Problem {
                summary: "Single sign-on was not completed".to_owned(),
                detail: "This login was not started in this browser, or more than 10 minutes ago."
                    .to_owned(),
                advice: "Start again.".to_owned(),
                link: None,
            };
            login::refused(&context, StatusCode::BAD_REQUEST, &problem)
        }
    };
    // A refused return may hold a login token that was not used; the page's
    // requests must not pass its address on. "no-referrer" would also remove
    // the "Origin" of its forms.
    response
        .headers_mut()
        .insert(REFERRER_POLICY, HeaderValue::from_static("origin"));
    // Each attempt needs a new start.
    if let Ok(value) = cookie(&app, "", 0).parse() {
        response.headers_mut().append(SET_COOKIE, value);
    }
    response
}

async fn complete(
    context: &PageContext,
    address: std::net::IpAddr,
    token: Secret,
    return_to: &str,
) -> Response {
    let app = context.app();
    if let Err(wait) = app.login_limit.attempt(address) {
        warn!(%address, "login refused: too many attempts");
        let problem = login::too_many(wait);
        return login::refused(context, StatusCode::TOO_MANY_REQUESTS, &problem);
    }
    let attempt = Attempt::LoginToken(token);
    let session = context.session().clone();
    match login::log_in(app.clone(), session, address, attempt).await {
        Ok(()) => Redirect::to(local_or_start(return_to)).into_response(),
        Err(Failed::Login(error)) => {
            warn!(%address, %error, "single sign-on failed");
            let problem = login::explain(&error);
            login::refused(context, StatusCode::FORBIDDEN, &problem)
        }
        Err(Failed::Session(error)) => {
            error!("{error:#}");
            WebError::Session.into_page(context)
        }
    }
}
