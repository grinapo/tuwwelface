//! Changes to users, rooms, files, servers and tokens, against a fake
//! homeserver.

mod common;

use common::forms::{encoded, send, ticket};
use common::html::{HOSTILE, title};
use common::setup::{Setup, is_login_form};
use common::{OWN_ORIGIN, client};
use reqwest::StatusCode;
use reqwest::header::{CACHE_CONTROL, CONTENT_TYPE, COOKIE, ORIGIN};
use serde_json::{Value, json};

/// Page of @alice:example.org, and the user in addresses of the homeserver.
const ALICE: &str = "/users/%40alice%3Aexample.org";
const ALICE_ID: &str = "@alice:example.org";
const ENCODED: &str = "%40alice%3Aexample.org";
/// Page of the room, and the room in addresses of the homeserver.
const ROOM: &str = "/rooms/%21a%3Aexample.org";
const ROOM_ID: &str = "!a:example.org";
const ENCODED_ROOM: &str = "%21a%3Aexample.org";
const V1: &str = "/_synapse/admin/v1";
const V2: &str = "/_synapse/admin/v2";
const TOKEN: &str = "secret-token_1";

fn account(text: &str, admin: bool) -> Value {
    json!({
        "name": ALICE_ID, "displayname": text, "admin": admin, "deactivated": false,
        "locked": false, "suspended": false, "erased": false,
        "threepids": [{ "medium": "email", "address": "a@example.org" }],
    })
}

/// A service whose homeserver has a user, a room, a file, another server and a
/// token, and accepts every change of them.
async fn setup(text: &str) -> (Setup, String) {
    let setup = Setup::new().await;
    let user = format!("{V2}/users/{ENCODED}");
    let room = format!("{V1}/rooms/{ENCODED_ROOM}");
    let tokens = format!("{V1}/registration_tokens");
    let mut answers = vec![
        (user.clone(), account(text, false)),
        (
            format!("{user}/devices"),
            json!({ "total": 2, "devices": [
                { "device_id": "ONE" }, { "device_id": text },
            ] }),
        ),
        (
            format!("{V1}/users/{ENCODED}/media"),
            json!({ "total": 3, "media": [] }),
        ),
        (
            room.clone(),
            json!({ "room_id": ROOM_ID, "name": text, "joined_members": 4,
                "joined_local_members": 2, "public": false }),
        ),
        (format!("{room}/block"), json!({ "block": false })),
        (
            format!("{V1}/media/example.org/file"),
            json!({ "media_info": { "user_id": ALICE_ID, "upload_name": text } }),
        ),
        (
            format!("{V1}/statistics/users/media"),
            json!({ "total": 0, "users": [] }),
        ),
        (
            format!("{V1}/federation/destinations/other.example"),
            json!({ "destination": "other.example" }),
        ),
        (
            tokens.clone(),
            json!({ "registration_tokens": [{ "token": TOKEN, "uses_allowed": 2,
                "pending": 0, "completed": 1, "expiry_time": 1_800_000_000_123_u64 }] }),
        ),
    ];
    let done = json!({});
    let started = json!({ "delete_id": "task1", "purge_id": "task2", "redact_id": "task3" });
    let counted = json!({ "total": 3, "deleted": 2 });
    for change in [
        format!("PUT {user}"),
        format!("PUT {V2}/users/%40new%3Aexample.org"),
        format!("POST {V1}/reset_password/{ENCODED}"),
        format!("PUT {V1}/suspend/{ENCODED}"),
        format!("POST {V1}/deactivate/{ENCODED}"),
        format!("POST {user}/delete_devices"),
        format!("POST {V1}/users/{ENCODED}/_allow_cross_signing_replacement_without_uia"),
        format!("POST {V1}/send_server_notice"),
        format!("POST {V1}/join/{ENCODED_ROOM}"),
        format!("PUT {room}/block"),
        format!("POST {room}/make_room_admin"),
        format!("PUT /_matrix/client/v3/directory/list/room/{ENCODED_ROOM}"),
        format!("DELETE {V1}/media/example.org/file"),
        format!("POST {V1}/federation/destinations/other.example/reset_connection"),
        format!("POST {tokens}/new"),
        format!("PUT {tokens}/{TOKEN}"),
        format!("DELETE {tokens}/{TOKEN}"),
    ] {
        answers.push((change, done.clone()));
    }
    for change in [
        format!("POST {V1}/user/{ENCODED}/redact"),
        format!("DELETE {V2}/rooms/{ENCODED_ROOM}"),
        format!("POST {V1}/purge_history/{ENCODED_ROOM}"),
    ] {
        answers.push((change, started.clone()));
    }
    for change in [
        format!("DELETE {V1}/users/{ENCODED}/media"),
        format!("DELETE {room}/forward_extremities"),
        format!("POST {V1}/media/delete"),
        format!("POST {V1}/purge_media_cache"),
    ] {
        answers.push((change, counted.clone()));
    }
    setup.homeserver.set(|state| state.answers.extend(answers));
    let cookie = setup.login_admin().await;
    (setup, cookie)
}

/// Address of the form, fields to send, and the change that follows.
type Case<'a> = (String, Vec<(&'a str, &'a str)>, String, Value);

fn user_cases() -> Vec<Case<'static>> {
    let page = |slug: &str| format!("{ALICE}/actions/{slug}");
    let user = format!("PUT {V2}/users/{ENCODED}");
    let suspend = format!("PUT {V1}/suspend/{ENCODED}");
    let deactivate = format!("POST {V1}/deactivate/{ENCODED}");
    let confirm = ("confirm", ALICE_ID);
    vec![
        (
            page("edit"),
            vec![
                ("old_displayname", "Alice"),
                ("displayname", "Alice B"),
                ("old_emails", "a@example.org"),
                ("emails", "a@example.org"),
            ],
            user.clone(),
            json!({ "displayname": "Alice B" }),
        ),
        (
            page("reset-password"),
            vec![("password", "p w&1"), ("repeated", "p w&1")],
            format!("POST {V1}/reset_password/{ENCODED}"),
            json!({ "new_password": "p w&1", "logout_devices": false }),
        ),
        (
            page("grant-admin"),
            vec![],
            user.clone(),
            json!({ "admin": true }),
        ),
        (page("lock"), vec![], user, json!({ "locked": true })),
        (page("suspend"), vec![], suspend, json!({ "suspend": true })),
        (
            page("deactivate"),
            vec![confirm],
            deactivate.clone(),
            json!({ "erase": false }),
        ),
        (
            page("erase"),
            vec![confirm],
            deactivate,
            json!({ "erase": true }),
        ),
        (
            page("redact"),
            vec![confirm, ("reason", "spam"), ("limit", "5")],
            format!("POST {V1}/user/{ENCODED}/redact"),
            json!({ "rooms": [], "limit": 5, "use_admin": false, "reason": "spam" }),
        ),
        (
            page("delete-media"),
            vec![confirm, ("count", "3")],
            format!("DELETE {V1}/users/{ENCODED}/media"),
            Value::Null,
        ),
        (
            page("delete-devices"),
            vec![confirm, ("device", "ONE"), ("device", "a%20b%2F")],
            format!("POST {V2}/users/{ENCODED}/delete_devices"),
            json!({ "devices": ["ONE", "a b/"] }),
        ),
        (
            page("join"),
            vec![("room", ROOM_ID)],
            format!("POST {V1}/join/{ENCODED_ROOM}"),
            json!({ "user_id": ALICE_ID }),
        ),
        (
            page("allow-cross-signing-reset"),
            vec![],
            format!("POST {V1}/users/{ENCODED}/_allow_cross_signing_replacement_without_uia"),
            json!({}),
        ),
        (
            page("notice"),
            vec![("text", "Hello")],
            format!("POST {V1}/send_server_notice"),
            json!({ "user_id": ALICE_ID, "content": { "msgtype": "m.text", "body": "Hello" } }),
        ),
    ]
}

fn room_cases() -> Vec<Case<'static>> {
    let page = |slug: &str| format!("{ROOM}/actions/{slug}");
    let room = format!("{V1}/rooms/{ENCODED_ROOM}");
    let confirm = ("confirm", ROOM_ID);
    vec![
        (
            page("make-admin"),
            vec![("user", ALICE_ID)],
            format!("POST {room}/make_room_admin"),
            json!({ "user_id": ALICE_ID }),
        ),
        (
            page("join"),
            vec![("user", ALICE_ID)],
            format!("POST {V1}/join/{ENCODED_ROOM}"),
            json!({ "user_id": ALICE_ID }),
        ),
        (
            page("publish"),
            vec![],
            format!("PUT /_matrix/client/v3/directory/list/room/{ENCODED_ROOM}"),
            json!({ "visibility": "public" }),
        ),
        (
            page("block"),
            vec![],
            format!("PUT {room}/block"),
            json!({ "block": true }),
        ),
        (
            page("reduce-extremities"),
            vec![confirm],
            format!("DELETE {room}/forward_extremities"),
            Value::Null,
        ),
        (
            page("purge-history"),
            vec![confirm, ("before", "2026-01-31")],
            format!("POST {V1}/purge_history/{ENCODED_ROOM}"),
            json!({ "purge_up_to_ts": 1_769_817_600_000_u64, "delete_local_events": false }),
        ),
        (
            page("delete"),
            vec![confirm, ("purge", "yes")],
            format!("DELETE {V2}/rooms/{ENCODED_ROOM}"),
            json!({ "purge": true, "block": false }),
        ),
    ]
}

fn server_cases() -> Vec<Case<'static>> {
    let tokens = format!("{V1}/registration_tokens");
    let server = ("confirm", "example.org");
    vec![
        (
            "/media/cleanup".to_owned(),
            vec![server, ("before", "2026-01-31"), ("larger_than", "10")],
            format!("POST {V1}/media/delete"),
            Value::Null,
        ),
        (
            "/media/purge-cache".to_owned(),
            vec![server, ("before", "2026-01-31")],
            format!("POST {V1}/purge_media_cache"),
            Value::Null,
        ),
        (
            "/media/example.org/file/delete".to_owned(),
            vec![("confirm", "mxc://example.org/file")],
            format!("DELETE {V1}/media/example.org/file"),
            Value::Null,
        ),
        (
            "/federation/other.example/reset".to_owned(),
            vec![],
            format!("POST {V1}/federation/destinations/other.example/reset_connection"),
            json!({}),
        ),
        (
            "/tokens/new".to_owned(),
            vec![("token", "abc"), ("uses_allowed", "1")],
            format!("POST {tokens}/new"),
            json!({ "token": "abc", "uses_allowed": 1 }),
        ),
        (
            "/tokens/update".to_owned(),
            vec![
                ("token", TOKEN),
                ("uses_allowed", ""),
                ("expiry", "2027-01-15"),
                ("old_expiry", "2027-01-15"),
                ("old_expiry_time", "1800000000123"),
            ],
            format!("PUT {tokens}/{TOKEN}"),
            json!({ "uses_allowed": null, "expiry_time": 1_800_000_000_123_u64 }),
        ),
        (
            "/tokens/delete".to_owned(),
            vec![("token", TOKEN)],
            format!("DELETE {tokens}/{TOKEN}"),
            Value::Null,
        ),
    ]
}

fn all_cases() -> Vec<Case<'static>> {
    let mut cases = user_cases();
    cases.extend(room_cases());
    cases.extend(server_cases());
    cases
}

#[tokio::test]
async fn confirmation_pages_change_nothing() {
    let (setup, cookie) = setup("Alice").await;
    for (path, fields, ..) in all_cases() {
        // These three are reached by a form of a list.
        let html = match path.as_str() {
            "/tokens/update" | "/tokens/delete" => continue,
            // Reached after the files were counted.
            "/media/cleanup" => {
                let asked = encoded(&[("before", "2026-01-31")]);
                let response = setup.post("/media/cleanup/count", &cookie, asked).await;
                response.text().await.unwrap()
            }
            _ if path.ends_with("/delete-devices") => {
                let chosen = encoded(&[("device", "ONE")]);
                let address = format!("{path}/choose");
                let response = setup.post(&address, &cookie, chosen).await;
                response.text().await.unwrap()
            }
            _ => setup.page(&path, &cookie).await,
        };
        assert!(html.contains("<form method=\"post\""), "{path}: {html}");
        assert!(!html.contains("role=\"alert\""), "{path}: {html}");
        let needs_typing = fields.iter().any(|(name, _)| *name == "confirm");
        assert_eq!(html.contains("name=\"confirm\""), needs_typing, "{path}");
    }
    let html = send(&setup, &cookie, "/tokens/change", &[("token", TOKEN)]).await;
    assert!(html.contains("action=\"/tokens/delete\""), "{html}");
    assert!(!title(&html).contains(TOKEN));
    assert_eq!(setup.homeserver.take_changes(), []);
}

#[tokio::test]
async fn confirmed_forms_change_what_they_name() {
    let (setup, cookie) = setup("Alice").await;
    for (path, fields, change, body) in all_cases() {
        let html = send(&setup, &cookie, &path, &fields).await;
        assert!(html.contains(": done."), "{path}: {html}");
        let changes = setup.homeserver.take_changes();
        assert_eq!(changes, [(change, body)], "{path}");
    }
    let notices = setup.page("/notices", &cookie).await;
    assert_eq!(
        notices.matches(": done.").count(),
        all_cases().len(),
        "{notices}"
    );
    assert!(notices.contains("href=\"/tasks/task1\""), "{notices}");
    // Neither tokens nor passwords are part of what is kept.
    assert!(!notices.contains(TOKEN) && !notices.contains("p w&"));
}

#[tokio::test]
async fn irreversible_changes_need_the_target_typed() {
    let (setup, cookie) = setup("Alice").await;
    for (path, mut fields, ..) in all_cases() {
        let Some(at) = fields.iter().position(|(name, _)| *name == "confirm") else {
            continue;
        };
        for wrong in ["", "yes"] {
            fields[at].1 = wrong;
            let html = send(&setup, &cookie, &path, &fields).await;
            assert!(html.contains("has to be typed"), "{path}: {html}");
        }
    }
    assert_eq!(setup.homeserver.take_changes(), []);
}

#[tokio::test]
async fn unusable_input_is_refused() {
    let (setup, cookie) = setup("Alice").await;
    let action = |slug: &str| format!("{ALICE}/actions/{slug}");
    let room = |slug: &str| format!("{ROOM}/actions/{slug}");
    for (path, fields) in [
        (
            action("reset-password"),
            &[("password", "a"), ("repeated", "b")][..],
        ),
        (action("reset-password"), &[]),
        (action("edit"), &[]),
        (action("join"), &[("room", "not a room")]),
        (action("notice"), &[("text", "  ")]),
        (action("redact"), &[("confirm", ALICE_ID), ("limit", "0")]),
        (action("delete-media"), &[("confirm", ALICE_ID)]),
        (action("delete-devices"), &[("confirm", ALICE_ID)]),
        (room("join"), &[("user", "@bob:other.example")]),
        (room("purge-history"), &[("confirm", ROOM_ID)]),
        ("/tokens/new".to_owned(), &[("token", "a/b")]),
        ("/tokens/new".to_owned(), &[("length", "65")]),
        (
            "/users/new".to_owned(),
            &[("name", "Upper"), ("password", "a"), ("repeated", "a")],
        ),
    ] {
        let response = setup.post(&path, &cookie, encoded(fields)).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{path}");
    }
    for path in [
        "/users/%40alice%3Aother.example/actions/lock",
        "/users/nobody/actions/lock",
        "/users/%40alice%3Aexample.org/actions/fly",
        "/media/other.example/file/delete",
        "/federation/example.org/reset",
    ] {
        let response = setup.post(path, &cookie, String::new()).await;
        assert!(response.status().is_client_error(), "{path}");
    }
    assert_eq!(setup.homeserver.take_changes(), []);
}

#[tokio::test]
async fn changes_need_a_session_and_the_own_site() {
    let (setup, cookie) = setup("Alice").await;
    for (path, fields, ..) in all_cases() {
        let html = send(&setup, "", &path, &fields).await;
        assert!(is_login_form(&html), "{path}: {html}");
        let foreign = client()
            .post(format!("{}{path}", setup.base))
            .header(ORIGIN, "https://evil.example")
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(COOKIE, &cookie)
            .body(encoded(&fields))
            .send()
            .await
            .unwrap();
        assert_eq!(foreign.status(), StatusCode::FORBIDDEN, "{path}");
    }
    assert_ne!(OWN_ORIGIN, "https://evil.example");
    assert_eq!(setup.homeserver.take_changes(), []);
}

#[tokio::test]
async fn administrators_cannot_lock_themselves_out() {
    let (setup, cookie) = setup("Alice").await;
    let own = "/users/%40admin%3Aexample.org/actions";
    for slug in ["revoke-admin", "lock", "suspend", "deactivate", "erase"] {
        let path = format!("{own}/{slug}");
        let fields = [("confirm", "@admin:example.org")];
        let response = setup.post(&path, &cookie, encoded(&fields)).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{slug}");
    }
    assert_eq!(setup.homeserver.take_changes(), []);
}

#[tokio::test]
async fn refused_changes_are_reported() {
    let (setup, cookie) = setup("Alice").await;
    setup.homeserver.set(|state| {
        state
            .answers
            .retain(|path, _| !path.starts_with("PUT ") && !path.starts_with("POST "));
    });
    let path = format!("{ALICE}/actions/lock");
    let html = send(&setup, &cookie, &path, &[]).await;
    assert!(
        html.contains("failed") && !html.contains(": done."),
        "{html}"
    );
    assert!(!html.contains("<b>text</b>"));
    let notices = setup.page("/notices", &cookie).await;
    assert!(notices.contains("class=\"failure\""), "{notices}");
    // With the date, as a session can last for days.
    let time = notices.split_once("<td class=\"time\">").unwrap().1;
    let time = time.split_once("</td>").unwrap().0;
    assert_eq!(time.len(), "2026-01-31 20:14:03 UTC".len(), "{time}");
}

#[tokio::test]
async fn refused_publishing_shows_how_to_get_the_right() {
    let (setup, cookie) = setup("Alice").await;
    setup.homeserver.set(|state| {
        let path = format!("PUT /_matrix/client/v3/directory/list/room/{ENCODED_ROOM}");
        state.answers.remove(&path);
        state.forbidden.insert(path);
    });
    let html = send(&setup, &cookie, &format!("{ROOM}/actions/publish"), &[]).await;
    assert!(html.contains("actions/make-admin\""), "{html}");
}

#[tokio::test]
async fn hostile_texts_are_shown_safely_in_forms() {
    let (setup, cookie) = setup(HOSTILE).await;
    let mut pages = vec![format!("{ALICE}/devices")];
    pages.extend(
        all_cases()
            .into_iter()
            .map(|(path, ..)| path)
            .filter(|path| path.starts_with("/users/") || path.starts_with("/rooms/"))
            .filter(|path| !path.ends_with("delete-devices") && !path.ends_with("publish")),
    );
    pages.push("/media/example.org/file/delete".to_owned());
    for path in pages {
        let html = setup.page(&path, &cookie).await;
        // Only the two scripts of the frame: htmx and the range selection.
        assert_eq!(html.matches("<script").count(), 2, "{path}");
        assert!(!html.contains('\u{202E}'), "{path}");
        assert!(!html.contains("<script>alert"), "{path}: {html}");
    }
}

#[tokio::test]
async fn existing_users_are_not_overwritten() {
    let (setup, cookie) = setup("Alice").await;
    let user = |name| {
        [
            ("name", name),
            ("password", "pw"),
            ("repeated", "pw"),
            ("displayname", ""),
        ]
    };
    let html = send(&setup, &cookie, "/users/new", &user("alice")).await;
    assert!(html.contains("already exists"), "{html}");
    assert_eq!(setup.homeserver.take_changes(), []);

    setup.homeserver.set(|state| {
        let path = format!("{V2}/users/%40new%3Aexample.org");
        state.missing.insert(path);
    });
    let html = send(&setup, &cookie, "/users/new", &user("new")).await;
    assert!(html.contains(": done."), "{html}");
    let change = format!("PUT {V2}/users/%40new%3Aexample.org");
    let body = json!({ "password": "pw" });
    assert_eq!(setup.homeserver.take_changes(), [(change, body)]);
}

/// A task that deleted the room, in this state.
fn deletion(status: &str) -> Value {
    json!({ "scheduled_tasks": [{
        "id": "task1", "action": "shutdown_and_purge_room", "status": status,
        "timestamp_ms": 1000, "resource_id": ROOM_ID,
    }] })
}

#[tokio::test]
async fn a_failed_purge_is_detected() {
    let (setup, cookie) = setup("Alice").await;
    let tasks = format!("{V1}/scheduled_tasks");
    setup.homeserver.set(|state| {
        state.answers.insert(tasks.clone(), deletion("active"));
    });
    let state = "/tasks/task1/state";
    let html = setup.page(state, &cookie).await;
    assert!(html.starts_with("<section hx-get="), "{html}");
    assert!(!html.contains("Checked"));

    setup.homeserver.set(|state| {
        state.answers.insert(tasks.clone(), deletion("complete"));
    });
    let html = setup.page(state, &cookie).await;
    assert!(!html.contains("hx-get"), "{html}");
    assert!(html.contains("still knows the room"), "{html}");

    setup.homeserver.set(|state| {
        let room = format!("{V1}/rooms/{ENCODED_ROOM}");
        state.answers.remove(&room);
        state.missing.insert(room);
    });
    let html = setup.page("/tasks/task1", &cookie).await;
    assert!(html.contains("does not know the room any more"), "{html}");

    let html = setup.page(state, "").await;
    assert!(html.contains("Session ended"), "{html}");
}

#[tokio::test]
async fn a_form_changes_something_only_once() {
    let (setup, cookie) = setup("Alice").await;
    let path = format!("{ALICE}/actions/delete-media");
    let ticket = ticket(&setup, &cookie).await;
    let fields = [("confirm", ALICE_ID), ("count", "3"), ("ticket", &ticket)];
    let body = encoded(&fields);
    let first = setup.post(&path, &cookie, body.clone()).await;
    assert!(first.text().await.unwrap().contains(": done."));
    assert_eq!(setup.homeserver.take_changes().len(), 1);
    // Reloading the result sends the same form again.
    let without = encoded(&fields[..2]);
    for body in [body, without] {
        let response = setup.post(&path, &cookie, body).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert!(response.text().await.unwrap().contains("already sent"));
    }
    assert_eq!(setup.homeserver.take_changes(), []);
}

#[tokio::test]
async fn notices_name_what_was_changed() {
    let (setup, cookie) = setup("Alice").await;
    let make_admin = format!("{ROOM}/actions/make-admin");
    send(&setup, &cookie, &make_admin, &[("user", ALICE_ID)]).await;
    let join = format!("{ALICE}/actions/join");
    send(&setup, &cookie, &join, &[("room", ROOM_ID)]).await;
    let edit = format!("{ALICE}/actions/edit");
    let fields = [("old_emails", "a@example.org"), ("emails", "b@example.org")];
    send(&setup, &cookie, &edit, &fields).await;
    let notices = setup.page("/notices", &cookie).await;
    for expected in [
        "Make room admin !a:example.org: @alice:example.org",
        "Join to a room @alice:example.org: !a:example.org",
        "Edit account @alice:example.org: e-mail addresses",
    ] {
        assert!(notices.contains(expected), "{expected}: {notices}");
    }
    assert!(!notices.contains("b@example.org"));
}

#[tokio::test]
async fn unchanged_fields_are_not_sent() {
    let (setup, cookie) = setup("Alice").await;
    let long = "n".repeat(2000);
    let edit = format!("{ALICE}/actions/edit");
    // A name with a hidden character, one that is too long to be set here, and
    // line breaks as browsers change them.
    for name in ["Al\u{200E}ice", long.as_str()] {
        let fields = [
            ("old_displayname", name),
            ("displayname", name),
            ("old_avatar_url", "a\nb"),
            ("avatar_url", "ab"),
            ("old_emails", "a@example.org"),
            ("emails", "c@example.org\r\n"),
        ];
        let html = send(&setup, &cookie, &edit, &fields).await;
        assert!(html.contains(": done."), "{html}");
        let body = json!({ "threepids": [{ "medium": "email", "address": "c@example.org" }] });
        let change = format!("PUT {V2}/users/{ENCODED}");
        assert_eq!(setup.homeserver.take_changes(), [(change, body)]);
    }
    let fields = [("displayname", long.as_str())];
    let html = send(&setup, &cookie, &edit, &fields).await;
    assert!(html.contains("longer than"), "{html}");
}

#[tokio::test]
async fn hidden_characters_can_be_seen_and_are_kept() {
    let (setup, cookie) = setup("Al\u{200E}ice").await;
    let html = setup.page(&format!("{ALICE}/actions/edit"), &cookie).await;
    assert!(
        html.contains("invisible characters: Al[U+200E]ice"),
        "{html}"
    );
    assert!(html.contains("value=\"Al&#8206;ice\""), "{html}");
}

#[tokio::test]
async fn messages_have_plain_line_breaks() {
    let (setup, cookie) = setup("Alice").await;
    let notice = format!("{ALICE}/actions/notice");
    send(&setup, &cookie, &notice, &[("text", "a\r\nb")]).await;
    let changes = setup.homeserver.take_changes();
    assert_eq!(changes[0].1["content"]["body"], "a\nb");
}

#[tokio::test]
async fn tokens_that_cannot_be_addressed_are_not_created() {
    let (setup, cookie) = setup("Alice").await;
    for token in [".", ".."] {
        let html = send(&setup, &cookie, "/tokens/new", &[("token", token)]).await;
        assert!(html.contains("A token has at most"), "{html}");
    }
    assert_eq!(setup.homeserver.take_changes(), []);
}

#[tokio::test]
async fn unusable_tokens_are_not_put_into_a_request() {
    let (setup, cookie) = setup("Alice").await;
    for path in ["/tokens/update", "/tokens/delete"] {
        for token in ["", ".", "..", "a/b", "a b"] {
            let html = send(&setup, &cookie, path, &[("token", token)]).await;
            assert!(
                html.contains("A token has at most"),
                "{path} {token:?}: {html}"
            );
        }
    }
    assert_eq!(setup.homeserver.take_changes(), []);
}

#[tokio::test]
async fn pages_with_tokens_are_not_stored_by_the_browser() {
    let (setup, cookie) = setup("Alice").await;
    let stored = |response: reqwest::Response| {
        response.headers()[CACHE_CONTROL]
            .to_str()
            .unwrap()
            .to_owned()
    };
    let list = stored(setup.get("/tokens", &cookie).await);
    let change = encoded(&[("token", TOKEN)]);
    let forms = stored(setup.post("/tokens/change", &cookie, change).await);
    assert_eq!([list, forms], ["private, no-store", "private, no-store"]);
    assert_eq!(
        stored(setup.get("/users", &cookie).await),
        "private, no-cache"
    );
}

#[tokio::test]
async fn changes_to_the_own_session_are_pointed_out() {
    let (setup, cookie) = setup("Alice").await;
    let admin = "/_synapse/admin/v2/users/%40admin%3Aexample.org";
    setup.homeserver.set(|state| {
        let account = json!({ "name": "@admin:example.org", "admin": true });
        state.answers.insert(admin.to_owned(), account);
    });
    let form = "/users/%40admin%3Aexample.org/actions/reset-password";
    let html = setup.page(form, &cookie).await;
    assert!(html.contains("may end this session"), "{html}");
    let other = setup
        .page(&format!("{ALICE}/actions/reset-password"), &cookie)
        .await;
    assert!(!other.contains("your own account"), "{other}");
}

#[tokio::test]
async fn devices_are_chosen_without_putting_them_into_the_address() {
    let (setup, cookie) = setup("Alice").await;
    let html = setup.page(&format!("{ALICE}/devices"), &cookie).await;
    let address = format!("{ALICE}/actions/delete-devices/choose");
    let form = format!("<form method=\"post\" action=\"{address}\">");
    assert!(html.contains(&form), "{html}");
    // Without a choice there is nothing to confirm.
    let response = setup.post(&address, &cookie, String::new()).await;
    let html = response.text().await.unwrap();
    assert!(!html.contains("name=\"confirm\""), "{html}");
    assert_eq!(setup.homeserver.take_changes(), []);
}
