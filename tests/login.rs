//! Login, sessions, logout and the status line, against a fake homeserver.

mod common;

use std::collections::HashSet;
use std::time::Duration;

use common::homeserver::{ADMIN, ADMIN_TOKEN, Mode, PASSWORD, USER_TOKEN};
use common::setup::{Setup, is_login_form, password, session_cookie, token};
use common::{OWN_ORIGIN, client};
use reqwest::StatusCode;
use reqwest::header::{CONTENT_TYPE, COOKIE, LOCATION, ORIGIN, SET_COOKIE};
use serde_json::json;
use tokio::time::sleep;
use tuwwelface::view::Section;

#[tokio::test]
async fn an_administrator_can_log_in_and_out() {
    let setup = Setup::new().await;
    let response = setup.post("/login", "", password("admin", PASSWORD)).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(response.headers()[LOCATION], "/rooms?page=2");
    let attributes = response.headers()[SET_COOKIE].to_str().unwrap();
    assert!(attributes.starts_with("__Host-session="));
    for attribute in [
        "HttpOnly",
        "Secure",
        "SameSite=Lax",
        "Path=/",
        "Max-Age=43200",
    ] {
        assert!(attributes.contains(attribute), "{attribute} is missing");
    }
    assert!(!attributes.contains("Domain"));

    let cookie = session_cookie(&response);
    let start = setup.page("/", &cookie).await;
    assert!(start.contains(ADMIN) && start.contains("tuwunel 2.1.1"));
    assert!(start.contains("action=\"/logout\"") && !is_login_form(&start));

    let response = setup.post("/logout", &cookie, String::new()).await;
    assert_eq!(response.status(), StatusCode::OK);
    let html = response.text().await.unwrap();
    assert!(html.contains("Logged out") && !html.contains(ADMIN));
    assert_eq!(setup.homeserver.revoked(), ["admin-token-1"]);
    assert!(is_login_form(&setup.page("/", &cookie).await));
}

#[tokio::test]
async fn ordinary_users_are_refused_and_their_token_is_revoked() {
    let setup = Setup::new().await;
    let response = setup.post("/login", "", password("user", PASSWORD)).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert!(!response.headers().contains_key(SET_COOKIE));
    assert!(
        response
            .text()
            .await
            .unwrap()
            .contains("Not an administrator")
    );
    assert_eq!(setup.homeserver.revoked(), ["user-token-1"]);

    let response = setup.post("/login", "", token(USER_TOKEN)).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        setup.homeserver.revoked().len(),
        1,
        "a pasted token was revoked"
    );
}

#[tokio::test]
async fn a_pasted_token_is_not_revoked() {
    let setup = Setup::new().await;
    let cookie = setup.login(&token(&format!("%20{ADMIN_TOKEN}%0A"))).await;
    assert!(setup.page("/", &cookie).await.contains("entered by you"));
    let response = setup.post("/logout", &cookie, String::new()).await;
    assert!(response.text().await.unwrap().contains("still valid"));
    assert!(setup.homeserver.revoked().is_empty());
}

#[tokio::test]
async fn wrong_credentials_show_the_form_again() {
    let setup = Setup::new().await;
    for body in [
        password("admin", "wrong-secret"),
        password("%22%3E%3Cscript%3E", "wrong-secret"),
        token("wrong-secret"),
    ] {
        let response = setup.post("/login", "", body).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert!(!response.headers().contains_key(SET_COOKIE));
        let html = response.text().await.unwrap();
        assert!(html.contains("value=\"/rooms?page=2\"") || html.contains("value=\"/\""));
        assert!(!html.contains("wrong-secret") && !html.contains("<script"));
        assert!(
            !html.contains("<b>"),
            "text of the homeserver is not escaped"
        );
    }
}

#[tokio::test]
async fn incomplete_forms_are_not_sent() {
    let setup = Setup::new().await;
    setup.homeserver.set(|state| state.mode = Mode::Silent);
    let long = password(&"a".repeat(256), PASSWORD);
    for body in [
        "",
        "method=other",
        "method=password&user=admin",
        "method=token&token=+",
        &long,
    ] {
        let response = setup.post("/login", "", body.to_owned()).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{body:?}");
    }
}

#[tokio::test]
async fn foreign_return_addresses_are_ignored() {
    let setup = Setup::new().await;
    let body = token(ADMIN_TOKEN) + "&return_to=%2F%2Fevil.example";
    let response = setup.post("/login", "", body).await;
    assert_eq!(response.headers()[LOCATION], "/");
    let cookie = session_cookie(&response);
    let response = setup
        .get("/login?return_to=https://evil.example", &cookie)
        .await;
    assert_eq!(response.headers()[LOCATION], "/");
}

#[tokio::test]
async fn attempts_are_limited_per_client() {
    let setup = Setup::new().await;
    let attempt = async |address: &'static str| {
        let request = client().post(format!("{}/login", setup.base));
        let request = request
            .header(ORIGIN, OWN_ORIGIN)
            .header("x-forwarded-for", address)
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(password("admin", "wrong"));
        request.send().await.unwrap().status()
    };
    for _ in 0..10 {
        assert_eq!(attempt("192.0.2.1").await, StatusCode::FORBIDDEN);
    }
    assert_eq!(attempt("192.0.2.1").await, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(attempt("192.0.2.1, 192.0.2.2").await, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn nothing_is_shown_without_a_session() {
    let setup = Setup::new().await;
    let forged = "__Host-session=AAAAAAAAAAAAAAAAAAAAAA";
    for cookie in ["", forged, "__Host-session=x", "__Host-session="] {
        for path in ["/", "/users", "/rooms?page=2"] {
            let html = setup.page(path, cookie).await;
            assert!(is_login_form(&html), "{path} with {cookie:?}");
            assert!(!html.contains("htmx") && !html.contains("2.1.1"));
        }
        let status = setup.page("/status", cookie).await;
        assert!(status.contains("Session ended") && !status.contains("hx-get"));
    }
}

#[tokio::test]
async fn login_replaces_the_session_id_and_the_old_login() {
    let setup = Setup::new().await;
    let first = setup.login_admin().await;
    let response = setup
        .post("/login", &first, password("admin", PASSWORD))
        .await;
    let second = session_cookie(&response);
    assert_ne!(first, second);
    assert_eq!(setup.homeserver.revoked(), ["admin-token-1"]);
    assert!(is_login_form(&setup.page("/", &first).await));
    assert!(setup.page("/", &second).await.contains(ADMIN));

    // An ID chosen by somebody else must not become a valid session.
    let planted = "__Host-session=AAAAAAAAAAAAAAAAAAAAAA";
    let response = setup
        .post("/login", planted, password("admin", PASSWORD))
        .await;
    assert_ne!(session_cookie(&response), planted);
    assert!(is_login_form(&setup.page("/", planted).await));
}

#[tokio::test]
async fn sessions_expire_and_polling_does_not_extend_them() {
    let lifetime = Duration::from_secs(2);
    let setup = Setup::with(|config| config.session.lifetime = lifetime).await;
    let polled = setup.login_admin().await;
    let used = setup.login_admin().await;
    for _ in 0..3 {
        tokio::time::sleep(Duration::from_millis(800)).await;
        setup.page("/status", &polled).await;
        let response = setup.get("/users", &used).await;
        assert!(response.headers().contains_key(SET_COOKIE), "not extended");
    }
    assert!(is_login_form(&setup.page("/", &polled).await));
    assert!(setup.page("/", &used).await.contains(ADMIN));

    setup.app.end_expired_sessions().await;
    assert_eq!(setup.homeserver.revoked(), ["admin-token-1"]);
}

#[tokio::test]
async fn an_invalid_token_ends_the_session() {
    let setup = Setup::new().await;
    for path in ["/status", "/users"] {
        let cookie = setup.login_admin().await;
        setup.homeserver.set(|state| state.tokens.clear());
        assert!(
            setup
                .page("/status", &cookie)
                .await
                .contains("Session ended")
        );
        assert!(is_login_form(&setup.page(path, &cookie).await) || path == "/status");
        assert!(is_login_form(&setup.page("/", &cookie).await));
    }
}

#[tokio::test]
async fn a_failed_revocation_is_reported() {
    let setup = Setup::new().await;
    let cookie = setup.login_admin().await;
    setup.homeserver.set(|state| state.mode = Mode::NoLogout);
    let response = setup.post("/logout", &cookie, String::new()).await;
    assert!(
        response
            .text()
            .await
            .unwrap()
            .contains("could not be revoked")
    );
    assert!(is_login_form(&setup.page("/", &cookie).await));
}

#[tokio::test]
async fn logout_needs_a_post_from_an_own_page() {
    let setup = Setup::new().await;
    let cookie = setup.login_admin().await;
    let get = setup.get("/logout", &cookie).await;
    assert_eq!(get.status(), StatusCode::METHOD_NOT_ALLOWED);
    let foreign = client()
        .post(format!("{}/logout", setup.base))
        .header(ORIGIN, "https://evil.example")
        .header(COOKIE, &cookie);
    let foreign = foreign.send().await.unwrap();
    assert_eq!(foreign.status(), StatusCode::FORBIDDEN);
    assert!(setup.page("/", &cookie).await.contains(ADMIN));
}

#[tokio::test]
async fn login_methods_follow_the_homeserver() {
    let setup = Setup::new().await;
    assert!(setup.page("/", "").await.contains("name=\"password\""));
    setup.homeserver.set(|state| state.mode = Mode::Restricted);
    let html = setup.page("/", "").await;
    assert!(!html.contains("name=\"password\"") && html.contains("single sign-on"));
    let response = setup.post("/login", "", token(ADMIN_TOKEN)).await;
    let html = response.text().await.unwrap();
    assert!(html.contains("Not offered by this server"));
}

#[tokio::test]
async fn faults_of_the_homeserver_are_explained() {
    let timeout = Duration::from_millis(1500);
    let setup = Setup::with(|config| config.homeserver.timeout = timeout).await;
    let cookie = setup.login_admin().await;
    for (mode, expected) in [
        (Mode::NotJson, "Unexpected answer"),
        (Mode::MissingFields, "Unexpected answer"),
        (Mode::Huge, "larger than"),
        (Mode::Redirect, "Unexpected answer"),
        (Mode::Silent, "did not answer in time"),
    ] {
        setup.homeserver.set(|state| state.mode = mode);
        let page = setup.page("/", &cookie).await;
        let status = setup.page("/status", &cookie).await;
        assert!(page.contains(expected), "{expected}: {page}");
        assert!(status.contains("No server status") && status.contains("every 15s"));
    }
    let offline = Setup::with(|config| {
        config.homeserver.url = "http://127.0.0.1:1".to_owned().try_into().unwrap();
    });
    let html = offline.await.page("/", "").await;
    assert!(html.contains("Homeserver not reachable"));
}

#[tokio::test]
async fn the_status_line_shows_what_is_running() {
    let setup = Setup::new().await;
    let cookie = setup.login_admin().await;
    let idle = setup.page("/status", &cookie).await;
    assert!(idle.contains("tuwunel 2.1.1 | lag ") && idle.contains("nothing is running"));
    assert!(idle.contains("hx-trigger=\"every 15s\""));

    setup.homeserver.set(|state| {
        state.version = "<script>".to_owned();
        state.tasks = vec![
            json!({ "action": "purge_history", "resource_id": "!a:<b>", "timestamp_ms": 1000 }),
            json!({ "action": "future", "timestamp_ms": u64::MAX, "extra": [] }),
        ];
    });
    let busy = setup.page("/status", &cookie).await;
    assert!(busy.contains("hx-trigger=\"every 2s\""));
    assert!(busy.contains("Server: purge_history !a:&#60;b&#62;, "));
    assert!(busy.contains("Server: future unknown target, 0 s"));
    assert!(!busy.contains("<script"));
}

#[tokio::test]
async fn pages_have_distinct_titles_and_no_inline_code() {
    let setup = Setup::new().await;
    let cookie = setup.login_admin().await;
    let mut titles = HashSet::new();
    let paths = Section::ALL.map(Section::slug);
    for path in paths.into_iter().chain(["", "no-such-page"]) {
        let html = setup.page(&format!("/{path}"), &cookie).await;
        let title = html.split("<title>").nth(1).unwrap();
        let title = title.split("</title>").next().unwrap();
        assert!(title.ends_with(" - tuwwelface"));
        assert!(titles.insert(title.to_owned()), "/{path} repeats a title");
        assert_eq!(html.matches("<script").count(), 2);
        assert!(html.contains("/htmx.min.js\" defer></script>"));
        assert!(html.contains("/select.js\" defer></script>"));
        for tag in html.split('<').filter_map(|tag| tag.split('>').next()) {
            for forbidden in ["style=", " on", "hx-on", "javascript:", "js:"] {
                assert!(!tag.contains(forbidden), "/{path}: <{tag}>");
            }
        }
        let current = usize::from(Section::from_slug(path).is_some());
        assert_eq!(html.matches("aria-current").count(), current);
    }
}

#[tokio::test]
async fn tokens_never_reach_the_browser() {
    let setup = Setup::new().await;
    let cookie = setup.login_admin().await;
    for path in ["/", "/users", "/status", "/nothing"] {
        let response = setup.get(path, &cookie).await;
        assert!(!format!("{:?}", response.headers()).contains("admin-token"));
        assert!(!response.text().await.unwrap().contains("admin-token"));
    }
}

/// Sends a form and leaves before the answer, as a closed window does.
async fn leave(setup: &Setup, path: &str, cookie: &str, body: String) {
    let request = client()
        .post(format!("{}{path}", setup.base))
        .header(ORIGIN, OWN_ORIGIN)
        .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(COOKIE, cookie)
        .body(body)
        .timeout(Duration::from_millis(300));
    let error = request.send().await.expect_err("an answer came too early");
    assert!(error.is_timeout(), "{error}");
}

#[tokio::test]
async fn a_browser_that_leaves_during_logout_does_not_keep_the_token_valid() {
    let setup = Setup::new().await;
    let cookie = setup.login_admin().await;
    setup.homeserver.set(|state| {
        let logout = "POST /_matrix/client/v3/logout".to_owned();
        state.slow.insert(logout, Duration::from_secs(1));
    });
    leave(&setup, "/logout", &cookie, String::new()).await;
    // As the program does before it stops.
    setup.app.finish_background_work().await;
    assert_eq!(setup.homeserver.revoked(), ["admin-token-1"]);
}

#[tokio::test]
async fn a_browser_that_leaves_during_login_does_not_lose_the_token() {
    let setup = Setup::with(|config| config.session.lifetime = Duration::from_secs(2)).await;
    setup.homeserver.set(|state| {
        let check = "GET /_synapse/admin/v1/scheduled_tasks".to_owned();
        state.slow.insert(check, Duration::from_secs(1));
    });
    leave(&setup, "/login", "", password("admin", PASSWORD)).await;
    // The login is completed, so its token is revoked when it expires.
    sleep(Duration::from_millis(3500)).await;
    setup.app.end_expired_sessions().await;
    assert_eq!(setup.homeserver.revoked(), ["admin-token-1"]);
}

#[tokio::test]
async fn a_failed_revocation_is_tried_again() {
    let setup = Setup::new().await;
    let cookie = setup.login_admin().await;
    setup.homeserver.set(|state| state.mode = Mode::NoLogout);
    setup.post("/logout", &cookie, String::new()).await;
    setup.app.end_expired_sessions().await;
    assert!(setup.homeserver.revoked().is_empty());

    setup.homeserver.set(|state| state.mode = Mode::Normal);
    setup.app.end_expired_sessions().await;
    assert_eq!(setup.homeserver.revoked(), ["admin-token-1"]);
    // Once it succeeded, it is not repeated.
    setup.app.end_expired_sessions().await;
    assert_eq!(setup.homeserver.revoked().len(), 1);
}

#[tokio::test]
async fn a_malformed_login_address_gets_a_complete_page() {
    let setup = Setup::new().await;
    let response = setup.get("/login?return_to=a&return_to=b", "").await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let html = response.text().await.unwrap();
    assert!(html.starts_with("<!DOCTYPE html>"), "{html}");
}
