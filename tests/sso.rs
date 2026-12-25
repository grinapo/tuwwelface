//! Login by single sign-on, against a fake homeserver.

mod common;

use common::html::HOSTILE;
use common::setup::{Setup, is_login_form};
use common::{OWN_ORIGIN, client};
use reqwest::header::{COOKIE, LOCATION, SET_COOKIE};
use reqwest::{Response, StatusCode, Url};
use serde_json::json;

const HOMESERVER: &str = "https://matrix.example.org/_matrix/client/v3/login/sso/redirect";

/// The `name=value` of the cookie whose name ends in `name`.
fn cookie(response: &Response, name: &str) -> Option<String> {
    let cookies = response.headers().get_all(SET_COOKIE).iter();
    cookies
        .filter_map(|value| value.to_str().ok()?.split(';').next())
        .find(|pair| pair.split('=').next().unwrap().ends_with(name))
        .map(str::to_owned)
}

/// Starts a login and returns the address at the homeserver and the cookie.
async fn start(setup: &Setup, path: &str) -> (Url, String) {
    let response = setup.get(path, "").await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let target = response.headers()[LOCATION].to_str().unwrap();
    let cookie = cookie(&response, "sso").expect("cookie");
    (Url::parse(target).unwrap(), cookie)
}

/// The path and query at which the homeserver sends the browser back.
fn back(at_homeserver: &Url, login_token: &str) -> String {
    let (_, back) = at_homeserver
        .query_pairs()
        .find(|(name, _)| name == "redirectUrl")
        .expect("redirectUrl");
    let back = back.strip_prefix(OWN_ORIGIN).expect("own address");
    format!("{back}&loginToken={login_token}")
}

#[tokio::test]
async fn the_login_page_offers_the_providers() {
    let setup = Setup::new().await;
    let html = setup.page("/login", "").await;
    assert!(!html.contains("/login/sso"), "{html}");

    setup
        .homeserver
        .set(|state| state.providers = Some(json!([])));
    let html = setup.page("/login?return_to=%2Frooms", "").await;
    assert!(
        html.contains("href=\"/login/sso?return_to=%2Frooms\""),
        "{html}"
    );

    setup.homeserver.set(|state| {
        state.providers = Some(json!([{ "id": "a b", "name": HOSTILE }, { "id": "plain" }]));
    });
    let html = setup.page("/login", "").await;
    assert!(html.contains("&#38;idp=a%20b\""), "{html}");
    assert!(html.contains("Log in with plain"), "{html}");
    assert!(!html.contains("<script>alert"), "{html}");
    assert!(!html.contains('\u{202E}'));
}

#[tokio::test]
async fn an_administrator_logs_in_and_returns_to_the_page() {
    let setup = Setup::new().await;
    let (target, cookie_sent) = start(&setup, "/login/sso?return_to=%2Frooms%3Fpage%3D2").await;
    assert!(target.as_str().starts_with(&format!("{HOMESERVER}?")));

    let response = setup
        .get(&back(&target, "login-token-admin"), &cookie_sent)
        .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(response.headers()[LOCATION], "/rooms?page=2");
    // The cookie of the login attempt is dropped.
    assert!(cookie(&response, "sso").unwrap().ends_with('='));
    let session = cookie(&response, "session").expect("session");
    let html = setup.page("/", &session).await;
    assert!(!is_login_form(&html), "{html}");

    // Logging out revokes the token.
    setup.post("/logout", &session, String::new()).await;
    assert_eq!(setup.homeserver.revoked().len(), 1);
}

#[tokio::test]
async fn providers_and_foreign_return_addresses() {
    let setup = Setup::new().await;
    let (target, cookie_sent) = start(
        &setup,
        "/login/sso?idp=a%2Fb%3F&return_to=%2F%2Fevil.example",
    )
    .await;
    assert!(
        target
            .as_str()
            .starts_with(&format!("{HOMESERVER}/a%2Fb%3F?")),
        "{target}"
    );
    let response = setup
        .get(&back(&target, "login-token-admin"), &cookie_sent)
        .await;
    assert_eq!(response.headers()[LOCATION], "/");

    let long = "a".repeat(256);
    let response = setup.get(&format!("/login/sso?idp={long}"), "").await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn other_users_are_refused_and_their_token_revoked() {
    let setup = Setup::new().await;
    let (target, cookie_sent) = start(&setup, "/login/sso").await;
    let response = setup
        .get(&back(&target, "login-token-user"), &cookie_sent)
        .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert!(cookie(&response, "session").is_none());
    let html = response.text().await.unwrap();
    assert!(html.contains("Not an administrator"), "{html}");
    assert!(!html.contains("login-token-user"), "{html}");
    assert_eq!(setup.homeserver.revoked().len(), 1);
}

#[tokio::test]
async fn returns_that_this_browser_did_not_start_are_refused() {
    let setup = Setup::new().await;
    let (target, cookie_sent) = start(&setup, "/login/sso").await;
    let (other_target, other_cookie) = start(&setup, "/login/sso").await;
    let own = back(&target, "login-token-admin");
    let cases = [
        // No cookie, as when someone is lured to a prepared address.
        (own.clone(), ""),
        // The cookie of another attempt.
        (own.clone(), other_cookie.as_str()),
        (
            back(&other_target, "login-token-admin"),
            cookie_sent.as_str(),
        ),
        (
            "/login/sso/return?loginToken=login-token-admin".to_owned(),
            cookie_sent.as_str(),
        ),
        ("/login/sso/return".to_owned(), ""),
    ];
    for (path, cookie_of_browser) in cases {
        let response = setup.get(&path, cookie_of_browser).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{path}");
        assert!(cookie(&response, "session").is_none(), "{path}");
        assert_eq!(response.headers()["referrer-policy"], "origin", "{path}");
        let html = response.text().await.unwrap();
        assert!(!html.contains("login-token-admin"), "{path}: {html}");
    }
    // The homeserver was never asked.
    assert!(setup.homeserver.revoked().is_empty());
}

#[tokio::test]
async fn a_used_or_wrong_login_token_is_refused() {
    let setup = Setup::new().await;
    let (target, cookie_sent) = start(&setup, "/login/sso").await;
    let response = setup.get(&back(&target, "nonsense"), &cookie_sent).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert!(cookie(&response, "session").is_none());
    let html = response.text().await.unwrap();
    assert!(!html.contains("nonsense"), "{html}");
}

#[tokio::test]
async fn returns_count_as_login_attempts() {
    let setup = Setup::new().await;
    let (target, cookie_sent) = start(&setup, "/login/sso").await;
    let path = back(&target, "nonsense");
    let mut last = StatusCode::OK;
    for _ in 0..11 {
        let request = client().get(format!("{}{path}", setup.base));
        let response = request.header(COOKIE, &cookie_sent).send().await.unwrap();
        last = response.status();
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
}
