//! Measurements of the homeserver, offered only if asked for at the start.

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;

use common::client;
use common::homeserver::PASSWORD;
use common::setup::{Setup, is_login_form, password};
use reqwest::StatusCode;
use reqwest::header::{CONTENT_TYPE, COOKIE, ORIGIN};
use serde_json::{Value, json};

fn log_file(name: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_file(&path);
    path
}

/// Answers full of things that must not get into the file.
fn answers() -> Vec<(String, Value)> {
    let user = "%40alicesecret%3Aexample.org";
    let room = "%21roomsecret%3Aexample.org";
    let v1 = format!("/_synapse/admin/v1/users/{user}");
    let v2 = format!("/_synapse/admin/v2/users/{user}");
    let room_path = format!("/_synapse/admin/v1/rooms/{room}");
    let entry = json!({ "room_id": "!roomsecret:example.org", "name": "namesecret",
        "joined_members": 3, "joined_local_members": 1 });
    [
        (
            "/_synapse/admin/v3/users".to_owned(),
            json!({ "total": 1, "users": [
                { "name": "@alicesecret:example.org", "displayname": "namesecret" }
            ] }),
        ),
        (v2.clone(), json!({ "name": "@alicesecret:example.org" })),
        (
            format!("{v2}/devices"),
            json!({ "devices": [{ "device_id": "devicesecret",
                "last_seen_ip": "192.0.2.77" }] }),
        ),
        (
            format!("{v1}/joined_rooms"),
            json!({ "joined_rooms": ["!roomsecret:example.org"], "total": 1 }),
        ),
        (
            format!("{v1}/memberships"),
            json!({ "memberships": { "!roomsecret:example.org": "join" } }),
        ),
        (
            format!("{v1}/accountdata"),
            json!({ "account_data": { "global": { "keysecret": { "a": "textsecret" } },
                "rooms": {} } }),
        ),
        (
            "/_synapse/admin/v1/rooms".to_owned(),
            json!({ "rooms": [entry.clone()], "total_rooms": 1 }),
        ),
        (room_path.clone(), entry),
        (
            format!("{room_path}/messages"),
            json!({ "chunk": [{ "event_id": "$eventsecret", "type": "m.room.message",
                "content": { "bodysecret": "textsecret" } }] }),
        ),
        (
            "/_synapse/admin/v1/registration_tokens".to_owned(),
            json!({ "registration_tokens": [{ "token": "tokensecret" }] }),
        ),
    ]
    .into()
}

/// Waits until the file says that a run has ended.
async fn finished(file: &PathBuf) -> String {
    for _ in 0..500 {
        let text = fs::read_to_string(file).unwrap();
        if text.contains("== complete") || text.contains("== stopped") {
            return text;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the measurements did not end");
}

#[tokio::test]
async fn without_the_switch_there_is_no_page() {
    let setup = Setup::new().await;
    let cookie = setup.login_admin().await;
    let response = setup.get("/devtest", &cookie).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = setup.post("/devtest", &cookie, String::new()).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(!setup.page("/", &cookie).await.contains("/devtest"));
}

#[tokio::test]
async fn measuring_needs_a_login_and_an_own_page() {
    let file = log_file("refused.log");
    let setup = Setup::measuring(&file).await;
    let response = setup.get("/devtest", "").await;
    assert!(is_login_form(&response.text().await.unwrap()));
    setup.post("/devtest", "", String::new()).await;
    let cookie = setup.login(&password("admin", PASSWORD)).await;
    let response = client()
        .post(format!("{}/devtest", setup.base))
        .header(ORIGIN, "https://elsewhere.example.net")
        .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(COOKIE, &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(fs::read_to_string(&file).unwrap(), "");
    let mode = fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o077, 0);
}

#[tokio::test]
async fn results_are_written_without_personal_data() {
    let file = log_file("measured.log");
    let setup = Setup::measuring(&file).await;
    setup
        .homeserver
        .set(|state| state.answers.extend(answers()));
    let cookie = setup.login_admin().await;
    assert!(setup.page("/", &cookie).await.contains("href=\"/devtest\""));
    assert!(
        setup
            .page("/devtest", &cookie)
            .await
            .contains("Start measuring")
    );
    let response = setup
        .post("/devtest", &cookie, "messages=true".to_owned())
        .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let text = finished(&file).await;
    for expected in [
        "== complete",
        "messages read",
        "user list: ",
        "fields of user list: ",
        ".users[].displayname:string",
        "rooms per user: 1 values, min 1, median 1, max 1",
        "messages there and back: 1 older, 1 newer, 0 missing",
        // Not answered by the fake homeserver.
        "refused, HTTP 404, M_UNRECOGNIZED",
    ] {
        assert!(
            text.contains(expected),
            "{expected:?} is missing in:\n{text}"
        );
    }
    for private in ["secret", "example.org", "192.0.2", "admin", "text of"] {
        assert!(!text.contains(private), "{private:?} is in:\n{text}");
    }
    assert!(setup.homeserver.take_changes().is_empty());
}
