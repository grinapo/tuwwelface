//! What is reported about a change that did not clearly succeed.

mod common;

use std::time::Duration;

use common::forms::send;
use common::homeserver::Fault;
use common::setup::Setup;
use tokio::net::TcpListener;

const LOCK: &str = "/users/%40alice%3Aexample.org/actions/lock";
const PUT: &str = "PUT /_synapse/admin/v2/users/%40alice%3Aexample.org";
const WHAT: &str = "Lock @alice:example.org";

async fn setup() -> (Setup, String) {
    let setup = Setup::with(|config| config.homeserver.timeout = Duration::from_secs(1)).await;
    setup.homeserver.set(|state| {
        state.answers.insert(PUT.to_owned(), serde_json::json!({}));
    });
    let cookie = setup.login_admin().await;
    (setup, cookie)
}

/// The texts of the error box and of the outcome of a result page. The advice
/// and time of the box are left out.
fn texts(html: &str) -> (String, String, String) {
    let part = |text: &str, start: &str, end: &str| {
        let rest = text.split_once(start).map_or("", |(_, rest)| rest);
        rest.split_once(end).map_or("", |(part, _)| part).to_owned()
    };
    let problem = part(html, "<section class=\"problem\"", "</section>");
    (
        part(&problem, "<h1>", "</h1>"),
        part(&problem, "<p>", "</p>"),
        part(html, "<p class=\"failure\">", "</p>"),
    )
}

/// Locks the user and checks the whole report about it.
async fn assert_unknown(setup: &Setup, cookie: &str, error: &str) {
    let html = send(setup, cookie, LOCK, &[]).await;
    let (summary, detail, outcome) = texts(&html);
    assert_eq!(summary, "Outcome unknown", "{html}");
    assert_eq!(detail, format!("{WHAT}: {error}."));
    assert_eq!(
        outcome,
        format!(
            "{WHAT}: outcome unknown, {error}. It may have been made, or may still be in \
             progress; check before you repeat it."
        )
    );
    assert!(!html.contains("Try again later"), "{html}");
}

#[tokio::test]
async fn a_late_answer_is_not_called_a_failure() {
    let (setup, cookie) = setup().await;
    setup.homeserver.set(|state| {
        state.late.insert(PUT.to_owned(), Duration::from_secs(30));
    });
    assert_unknown(&setup, &cookie, "no answer within 1 s").await;
}

#[tokio::test]
async fn an_unusable_answer_is_not_called_a_failure() {
    let (setup, cookie) = setup().await;
    for (fault, error) in [
        (
            Fault::Unusable,
            "unexpected answer, HTTP 200 OK: invalid JSON or missing fields at line 1, column 1",
        ),
        (
            Fault::Gateway,
            "unexpected answer, HTTP 502 Bad Gateway: not a Matrix error message",
        ),
    ] {
        setup.homeserver.set(|state| {
            state.faults.insert(PUT.to_owned(), fault);
        });
        assert_unknown(&setup, &cookie, error).await;
    }
}

#[tokio::test]
async fn a_lost_connection_is_not_called_a_failure() {
    let (setup, cookie) = setup().await;
    setup.homeserver.set(|state| {
        state.faults.insert(PUT.to_owned(), Fault::Cut);
    });
    let html = send(&setup, &cookie, LOCK, &[]).await;
    let (summary, detail, outcome) = texts(&html);
    assert_eq!(summary, "Outcome unknown", "{html}");
    let lost = format!("{WHAT}: the connection to the homeserver was lost: ");
    assert!(detail.starts_with(&lost), "{detail}");
    assert!(outcome.contains("outcome unknown"), "{outcome}");
}

#[tokio::test]
async fn a_refusal_is_reported_once_as_a_failure() {
    let (setup, cookie) = setup().await;
    setup.homeserver.set(|state| {
        state.forbidden.insert(PUT.to_owned());
    });
    let html = send(&setup, &cookie, LOCK, &[]).await;
    let (summary, detail, outcome) = texts(&html);
    let error = "HTTP 403 Forbidden, M_FORBIDDEN: &#60;b&#62;text&#60;/b&#62; of the homeserver";
    assert_eq!(summary, "Refused by the homeserver", "{html}");
    assert_eq!(detail, format!("{WHAT} failed: {error}"));
    assert_eq!(outcome, format!("{WHAT}: failed: {error}"));
}

#[tokio::test]
async fn nothing_is_unknown_if_the_change_was_not_sent() {
    let (setup, cookie) = setup().await;
    // Creating a user first looks whether there is one already.
    setup.homeserver.set(|state| {
        let read = "GET /_synapse/admin/v2/users/%40new%3Aexample.org";
        state.slow.insert(read.to_owned(), Duration::from_secs(30));
    });
    let fields = [("name", "new"), ("password", "pw"), ("repeated", "pw")];
    let html = send(&setup, &cookie, "/users/new", &fields).await;
    let (_, _, outcome) = texts(&html);
    assert_eq!(
        outcome,
        "Create user @new:example.org: failed: no answer within 1 s"
    );
    assert_eq!(setup.homeserver.take_changes(), []);
}

#[tokio::test]
async fn a_connection_that_is_not_made_is_not_a_missing_answer() {
    // Accepts connections, but never answers the TLS greeting.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("https://{}", listener.local_addr().unwrap());
    let setup = Setup::with(|config| {
        config.homeserver.url = url.try_into().unwrap();
        config.homeserver.timeout = Duration::from_secs(1);
    })
    .await;
    let html = setup.page("/login", "").await;
    assert!(html.contains("the homeserver cannot be reached"), "{html}");
    assert!(!html.contains("no answer within"), "{html}");
}
