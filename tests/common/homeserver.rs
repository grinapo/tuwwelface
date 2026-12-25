//! A fake homeserver with one administrator and one ordinary user.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::Request;
use axum::http::StatusCode;
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE, LOCATION};
use axum::response::{IntoResponse, Response};
use futures_util::stream;
use serde_json::{Value, json};

pub const ADMIN: &str = "@admin:example.org";
pub const PASSWORD: &str = "correct-password";
/// A token of the administrator that exists independently of any login here.
pub const ADMIN_TOKEN: &str = "pasted-admin-token";
pub const USER_TOKEN: &str = "pasted-user-token";

/// How the homeserver answers.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum Mode {
    #[default]
    Normal,
    /// Logout fails.
    NoLogout,
    /// No password login and no admin API.
    Restricted,
    NotJson,
    MissingFields,
    Huge,
    Redirect,
    /// Never answers.
    Silent,
}

/// What goes wrong with the answer to one request. The request itself is
/// carried out and recorded as usual.
#[derive(Clone, Copy)]
pub enum Fault {
    /// Success, but the body is not JSON.
    Unusable,
    /// The connection is closed in the middle of the answer.
    Cut,
    /// The error page of a proxy that gave up waiting.
    Gateway,
}

impl Fault {
    fn answer(self) -> Response {
        match self {
            Self::Unusable => "<html>".into_response(),
            Self::Cut => {
                let lost = std::io::Error::other("connection lost");
                let parts = [Ok(Bytes::from_static(b"{")), Err(lost)];
                Body::from_stream(stream::iter(parts)).into_response()
            }
            Self::Gateway => (StatusCode::BAD_GATEWAY, "<html>").into_response(),
        }
    }
}

#[derive(Default)]
pub struct State {
    pub mode: Mode,
    pub tokens: HashSet<String>,
    pub revoked: Vec<String>,
    pub tasks: Vec<Value>,
    pub version: String,
    /// Answers to administrators by path, for everything not built in here.
    pub answers: HashMap<String, Value>,
    /// Like `answers`, for answers that are not JSON.
    pub files: HashMap<String, Vec<u8>>,
    /// Path and query of the requests that `answers` or `files` was used for,
    /// or that nothing was found for.
    pub requests: Vec<String>,
    /// Method, path and body of the requests that were not GET.
    pub changes: Vec<(String, Value)>,
    /// Changes, as method and path, that are refused for lack of rights.
    pub forbidden: HashSet<String>,
    /// Paths of things that the homeserver does not have, and changes, as
    /// method and path, of such things.
    pub missing: HashSet<String>,
    /// Requests, as method and path, whose answer goes wrong.
    pub faults: HashMap<String, Fault>,
    /// Requests that are only carried out after a while, and not at all if the
    /// caller gives up before.
    pub slow: HashMap<String, Duration>,
    /// Requests that are carried out at once and answered after a while.
    pub late: HashMap<String, Duration>,
    /// Offers single sign-on with these providers.
    pub providers: Option<Value>,
    logins: usize,
}

#[derive(Clone)]
pub struct Homeserver {
    pub url: String,
    state: Arc<Mutex<State>>,
}

impl Homeserver {
    pub async fn start() -> Self {
        let state = Arc::new(Mutex::new(State {
            tokens: [ADMIN_TOKEN, USER_TOKEN].map(str::to_owned).into(),
            version: "2.1.1".to_owned(),
            ..State::default()
        }));
        let shared = state.clone();
        let router = Router::new().fallback(move |request: Request| answer(shared, request));
        let url = super::serve(router).await;
        Self { url, state }
    }

    pub fn set(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.state.lock().unwrap());
    }

    /// Returns and forgets the recorded requests.
    pub fn take_requests(&self) -> Vec<String> {
        std::mem::take(&mut self.state.lock().unwrap().requests)
    }

    /// Returns and forgets the recorded changes.
    pub fn take_changes(&self) -> Vec<(String, Value)> {
        std::mem::take(&mut self.state.lock().unwrap().changes)
    }

    pub fn revoked(&self) -> Vec<String> {
        self.state.lock().unwrap().revoked.clone()
    }
}

fn error(status: StatusCode, code: &str) -> Response {
    reply(
        status,
        &json!({ "errcode": code, "error": "<b>text</b> of the homeserver" }),
    )
}

fn reply(status: StatusCode, body: &Value) -> Response {
    (
        status,
        [(CONTENT_TYPE, "application/json")],
        body.to_string(),
    )
        .into_response()
}

async fn answer(state: Arc<Mutex<State>>, request: Request) -> Response {
    let method = request.method().to_string();
    let path = request.uri().path().to_owned();
    let query = request.uri().query().unwrap_or_default().to_owned();
    let token = request
        .headers()
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok()?.strip_prefix("Bearer "))
        .map(str::to_owned);
    let body: Bytes = axum::body::to_bytes(request.into_body(), 100_000)
        .await
        .unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();

    let name = format!("{method} {path}");
    let slow = state.lock().unwrap().slow.get(&name).copied();
    if let Some(delay) = slow {
        tokio::time::sleep(delay).await;
    }
    let mode = state.lock().unwrap().mode;
    match mode {
        Mode::NotJson => return "<html>".into_response(),
        Mode::MissingFields => return reply(StatusCode::OK, &json!({ "unknown": 1 })),
        Mode::Huge => return " ".repeat(33 * 1024 * 1024).into_response(),
        Mode::Redirect => {
            return (StatusCode::FOUND, [(LOCATION, "http://127.0.0.1:1/")]).into_response();
        }
        Mode::Silent => tokio::time::sleep(Duration::from_secs(600)).await,
        Mode::Normal | Mode::NoLogout | Mode::Restricted => {}
    }

    let (response, late) = {
        let mut state = state.lock().unwrap();
        let response = handle(&mut state, mode, &method, &path, query, token, body);
        let fault = state.faults.get(&name).map(|fault| fault.answer());
        (fault.unwrap_or(response), state.late.get(&name).copied())
    };
    if let Some(delay) = late {
        tokio::time::sleep(delay).await;
    }
    response
}

fn handle(
    state: &mut State,
    mode: Mode,
    method: &str,
    path: &str,
    query: String,
    token: Option<String>,
    body: Value,
) -> Response {
    let known = token
        .as_ref()
        .is_some_and(|token| state.tokens.contains(token));
    let user = match token.as_deref() {
        Some(token) if token == USER_TOKEN || token.starts_with("user-") => "@user:example.org",
        _ => ADMIN,
    };
    match (method, path) {
        ("GET", "/_matrix/client/v3/login") => {
            let kinds: &[&str] = match mode {
                Mode::Restricted => &["m.login.sso"],
                _ => &["m.login.token", "m.login.password", "org.example.unknown"],
            };
            let mut flows: Vec<_> = kinds.iter().map(|kind| json!({ "type": kind })).collect();
            if let Some(providers) = &state.providers {
                flows.push(json!({ "type": "m.login.sso", "identity_providers": providers }));
            }
            reply(StatusCode::OK, &json!({ "flows": flows }))
        }
        // The login token of single sign-on names the user, for simplicity.
        ("POST", "/_matrix/client/v3/login") if body["type"] == "m.login.token" => {
            let user = match body["token"].as_str() {
                Some("login-token-admin") => "admin",
                Some("login-token-user") => "user",
                _ => return error(StatusCode::FORBIDDEN, "M_FORBIDDEN"),
            };
            state.logins += 1;
            let token = format!("{user}-token-{}", state.logins);
            state.tokens.insert(token.clone());
            let id = format!("@{user}:example.org");
            let answer = json!({ "user_id": id, "access_token": token, "device_id": "D" });
            reply(StatusCode::OK, &answer)
        }
        ("POST", "/_matrix/client/v3/login") => {
            let user = body["identifier"]["user"].as_str().unwrap_or_default();
            if body["password"] != PASSWORD || !["admin", "user"].contains(&user) {
                return error(StatusCode::FORBIDDEN, "M_FORBIDDEN");
            }
            state.logins += 1;
            let token = format!("{user}-token-{}", state.logins);
            state.tokens.insert(token.clone());
            let id = format!("@{user}:example.org");
            let answer = json!({ "user_id": id, "access_token": token, "device_id": "D" });
            reply(StatusCode::OK, &answer)
        }
        ("GET", "/_synapse/admin/v1/server_version") => {
            let answer = json!({ "server_version": state.version });
            reply(StatusCode::OK, &answer)
        }
        _ if !known => error(StatusCode::UNAUTHORIZED, "M_UNKNOWN_TOKEN"),
        ("GET", "/_matrix/client/v3/account/whoami") => {
            reply(StatusCode::OK, &json!({ "user_id": user }))
        }
        ("POST", "/_matrix/client/v3/logout") if mode == Mode::NoLogout => {
            error(StatusCode::INTERNAL_SERVER_ERROR, "M_UNKNOWN")
        }
        ("POST", "/_matrix/client/v3/logout") => {
            let token = token.unwrap();
            state.tokens.remove(&token);
            state.revoked.push(token);
            reply(StatusCode::OK, &json!({}))
        }
        ("GET", "/_synapse/admin/v1/scheduled_tasks")
            if mode != Mode::Restricted && query == "status=active" =>
        {
            if user != ADMIN {
                return error(StatusCode::FORBIDDEN, "M_FORBIDDEN");
            }
            reply(StatusCode::OK, &json!({ "scheduled_tasks": state.tasks }))
        }
        _ => {
            state.requests.push(format!("{method} {path}?{query}"));
            // Changes are answered by the entry for their method and path.
            if method != "GET" {
                state.changes.push((format!("{method} {path}"), body));
                let change = format!("{method} {path}");
                if state.forbidden.contains(&change) {
                    return error(StatusCode::FORBIDDEN, "M_FORBIDDEN");
                }
                if state.missing.contains(&change) {
                    return error(StatusCode::NOT_FOUND, "M_NOT_FOUND");
                }
                return match state.answers.get(&change) {
                    Some(answer) if user == ADMIN => reply(StatusCode::OK, answer),
                    Some(_) => error(StatusCode::FORBIDDEN, "M_FORBIDDEN"),
                    None => error(StatusCode::NOT_FOUND, "M_UNRECOGNIZED"),
                };
            }
            if state.missing.contains(path) {
                return error(StatusCode::NOT_FOUND, "M_NOT_FOUND");
            }
            if let Some(content) = state.files.get(path)
                && user == ADMIN
            {
                // The type is wrong on purpose.
                return ([(CONTENT_TYPE, "text/html")], content.clone()).into_response();
            }
            match state.answers.get(path) {
                Some(answer) if user == ADMIN => reply(StatusCode::OK, answer),
                _ => error(StatusCode::NOT_FOUND, "M_UNRECOGNIZED"),
            }
        }
    }
}
