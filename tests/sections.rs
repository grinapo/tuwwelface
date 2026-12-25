//! Media statistics, federation, tasks, directory, tokens and reports, against
//! a fake homeserver.

mod common;

use std::collections::HashSet;
use std::time::Duration;

use common::homeserver::Mode;
use common::html::{HOSTILE, assert_harmless, first_cells, title};
use common::setup::{Setup, is_login_form};
use futures_util::future::join_all;
use reqwest::StatusCode;
use serde_json::{Value, json};

const STATISTICS: &str = "/_synapse/admin/v1/statistics/users/media";
const DESTINATIONS: &str = "/_synapse/admin/v1/federation/destinations";
const DIRECTORY: &str = "/_matrix/client/v3/publicRooms";
const TOKENS: &str = "/_synapse/admin/v1/registration_tokens";
const TASKS: &str = "/_synapse/admin/v1/scheduled_tasks";
const NO_LIMIT: &str = "limit=9007199254740991";
const TIME: u64 = 1_769_890_443_000;
/// About a hundred years.
const LONG: u64 = 3_153_600_000_000;
const TIME_TEXT: &str = "2026-01-31 20:14:03 UTC";

/// Pages that consist of one table.
const LISTS: [&str; 5] = ["/media", "/federation", "/directory", "/tokens", "/tasks"];
const SERVER: &str = "/federation/other.example";

/// Answers in which every text chosen by others is `text`.
fn answers(text: &str) -> Vec<(String, Value)> {
    let task = |id: &str, action: &str, status: &str, target: &str| {
        json!({
            "id": id, "action": action, "status": status, "timestamp_ms": TIME,
            "resource_id": target,
        })
    };
    let mut failed = task("t/1", "redact_all_events", "failed", "@bob:example.org");
    failed["error"] = json!(text);
    failed["result"] = json!({ "failed_redactions": { text: text } });
    let mut odd = task(text, text, text, text);
    odd["result"] = Value::Null;
    let failing = json!({
        "destination": "other.example", "retry_last_ts": TIME, "retry_interval": 90_000,
        "failure_ts": TIME, "last_successful_stream_ordering": null,
    });
    let healthy = |name: &str| {
        json!({
            "destination": name, "retry_last_ts": 0, "retry_interval": 0,
            "failure_ts": null, "last_successful_stream_ordering": null,
        })
    };
    vec![
        (
            STATISTICS.to_owned(),
            json!({ "total": 2, "users": [
                { "user_id": "@alice:example.org", "displayname": text,
                  "media_count": 7, "media_length": 1536 },
                { "user_id": text, "displayname": null, "media_count": 0, "media_length": 0 },
            ] }),
        ),
        (
            DESTINATIONS.to_owned(),
            json!({ "total": 2, "destinations": [failing, healthy(text)] }),
        ),
        (format!("{DESTINATIONS}/other.example"), failing),
        (
            format!("{DESTINATIONS}/down.example"),
            // A pause that reaches far beyond today.
            json!({ "destination": "down.example", "failure_ts": TIME,
                "retry_last_ts": TIME, "retry_interval": LONG }),
        ),
        (
            format!("{DESTINATIONS}/well.example"),
            healthy("well.example"),
        ),
        (
            format!("{DESTINATIONS}/other.example/rooms"),
            json!({ "total": 2, "rooms": [
                { "room_id": "!a:example.org", "stream_ordering": 0 },
                { "room_id": text, "stream_ordering": 0 },
            ] }),
        ),
        (
            "/_synapse/admin/v1/rooms".to_owned(),
            json!({ "total_rooms": 1, "rooms": [{ "room_id": "!a:example.org", "name": text }] }),
        ),
        (
            DIRECTORY.to_owned(),
            json!({ "chunk": [
                { "room_id": "!a:example.org", "name": text, "canonical_alias": text,
                  "topic": text, "num_joined_members": 42, "world_readable": true,
                  "guest_can_join": true, "join_rule": text, "room_type": "m.space" },
                { "room_id": text, "num_joined_members": 1, "world_readable": false,
                  "guest_can_join": false },
            ] }),
        ),
        (
            TOKENS.to_owned(),
            json!({ "registration_tokens": [
                { "token": text, "uses_allowed": 5, "pending": 0, "completed": 3,
                  "expiry_time": TIME },
                { "token": "endless", "uses_allowed": null, "pending": 0, "completed": 0,
                  "expiry_time": null },
            ] }),
        ),
        (
            TASKS.to_owned(),
            json!({ "scheduled_tasks": [
                failed,
                task("t2", "shutdown_and_purge_room", "complete", "!a:example.org"),
                odd,
            ] }),
        ),
    ]
}

async fn with_answers(text: &str) -> (Setup, String) {
    let setup = Setup::new().await;
    setup
        .homeserver
        .set(|state| state.answers.extend(answers(text)));
    let cookie = setup.login_admin().await;
    (setup, cookie)
}

fn assert_contains(path: &str, html: &str, expected: &[&str]) {
    assert!(!html.contains("role=\"alert\""), "{path}: {html}");
    for expected in expected {
        assert!(html.contains(expected), "{path} lacks {expected}: {html}");
    }
}

#[tokio::test]
async fn every_page_shows_its_data() {
    let (setup, cookie) = with_answers("Text").await;
    let moment = format!("<td class=\"time\">{TIME_TEXT}</td>");
    let shared = format!("{SERVER}/rooms");
    for (path, expected) in [
        (
            "/media",
            &[
                "<a href=\"/users/%40alice%3Aexample.org/media\">@alice:example.org</a>",
                "<bdi>Text</bdi>",
                ">7<",
                ">1.5 KiB<",
                "1 to 2 of 2",
                "action=\"/media/find\"",
            ][..],
        ),
        (
            "/federation",
            &[
                "<a href=\"/federation/other.example\">other.example</a>",
                ">failed earlier<",
                "<td class=\"time\">no failures</td>",
                ">1 min 30 s<",
                &moment,
            ],
        ),
        (
            SERVER,
            &[
                "<dd>failed earlier</dd>",
                TIME_TEXT,
                "<dd>at any time</dd>",
                "A reset removes the record",
                "href=\"/federation/other.example/rooms\"",
            ],
        ),
        (
            "/federation/down.example",
            &[
                "<span class=\"mark warning\">failing</span>",
                " UTC or later",
            ],
        ),
        (
            "/federation/well.example",
            &["<dd>no failures</dd>", "<dd>at any time</dd>"],
        ),
        (
            &shared,
            &[
                "<bdi>Text</bdi>",
                "href=\"/rooms/%21a%3Aexample.org\"",
                "1 to 2 of 2",
            ],
        ),
        (
            "/directory",
            &[
                "href=\"/rooms/%21a%3Aexample.org\"",
                ">42<",
                "<bdi>Text</bdi>",
                ">readable by all<",
                ">open to guests<",
                ">space<",
            ],
        ),
        (
            "/tokens",
            &[">endless<", ">3<", ">5<", ">no limit<", &moment],
        ),
        (
            "/tasks",
            &[
                "<a href=\"/tasks/t%2F1\">t/1</a>",
                "Redact events of user",
                "href=\"/users/%40bob%3Aexample.org\"",
                "Delete room",
                "href=\"/rooms/%21a%3Aexample.org\"",
                "<span class=\"mark warning\">failed</span>",
                &moment,
            ],
        ),
        (
            "/tasks/t%2F1",
            &[
                "<dd class=\"failure\">Text</dd>",
                "failed_redactions",
                "<pre>",
            ],
        ),
        (
            "/tasks/t2",
            &[
                "Delete room",
                "It could not be checked whether the room is gone",
            ],
        ),
        (
            "/reports",
            &[
                "#admins:example.org",
                "href=\"/rooms?q=%23admins%3Aexample.org\"",
                "report_room",
            ],
        ),
    ] {
        let html = setup.page(path, &cookie).await;
        assert_contains(path, &html, expected);
        assert_eq!(html.matches("aria-current=\"page\"").count(), {
            // The menu, and the tabs of a server.
            1 + usize::from(path.starts_with("/federation/"))
        });
    }
    let html = setup.page("/tasks/t%2F1", &cookie).await;
    assert!(!html.contains("whether the room is gone"));
}

#[tokio::test]
async fn hostile_texts_are_shown_safely() {
    let (setup, cookie) = with_answers(HOSTILE).await;
    let shared = format!("{SERVER}/rooms");
    let odd_task = "/tasks/%22%27%3E%3Cscript%3Ealert%281%29%3C%2Fscript%3E%E2%80%AE%0A%7B%7B%207%2A7%20%7D%7D";
    let others = [shared.as_str(), "/tasks/t%2F1", odd_task];
    for path in LISTS.into_iter().chain(others) {
        let html = setup.page(path, &cookie).await;
        assert!(!html.contains("role=\"alert\""), "{path}: {html}");
        assert_harmless(path, &html);
    }
    // An unknown task is named in the page, too.
    let html = setup
        .page("/tasks/%3Cscript%3Ealert%281%29%E2%80%AE", &cookie)
        .await;
    assert_harmless(
        "unknown task",
        &html.replace("&#60;script&#62;alert", "&#60;script&#62;"),
    );
    assert!(html.contains("does not know this task"), "{html}");
}

#[tokio::test]
async fn every_column_can_be_sorted() {
    let (setup, cookie) = with_answers(HOSTILE).await;
    let shared = format!("{SERVER}/rooms");
    for path in LISTS.into_iter().chain([shared.as_str()]) {
        let html = setup.page(path, &cookie).await;
        let rows = first_cells(&html).len();
        assert!(rows > 1, "{path}");
        let head = html.split("<thead>").nth(1).unwrap();
        let head = head.split("</thead>").next().unwrap();
        assert_eq!(head.matches("?sort=").count(), head.matches("<th ").count());
        let mut titles = HashSet::from([title(&html).to_owned()]);
        for part in head.split("href=\"").skip(1) {
            let up = part.split('"').next().unwrap();
            for address in [up.to_owned(), up.replace("?sort=", "?sort=-")] {
                let html = setup.page(&address, &cookie).await;
                assert_eq!(first_cells(&html).len(), rows, "{address}");
                assert_eq!(html.matches("aria-sort").count(), 1, "{address}");
                assert!(titles.insert(title(&html).to_owned()), "{address}");
            }
        }
    }
}

#[tokio::test]
async fn lists_are_searched_and_divided_here() {
    let setup = Setup::new().await;
    let servers: Vec<_> = (0..230)
        .map(|n| json!({ "destination": format!("s{n:03}.Example"), "failure_ts": n }))
        .collect();
    setup.homeserver.set(|state| {
        let answer = json!({ "destinations": servers, "total": 230 });
        state.answers.insert(DESTINATIONS.to_owned(), answer);
    });
    let cookie = setup.login_admin().await;

    let html = setup.page("/federation?sort=-server&page=3", &cookie).await;
    let cells = first_cells(&html);
    assert_eq!((cells.len(), cells[29]), (30, "s000.Example"));
    assert!(html.contains("201 to 230 of 230"));

    let path = "/federation?q=+S1+&sort=-server&page=2";
    let html = setup.page(path, &cookie).await;
    assert_eq!(
        title(&html),
        "Federation matching &#34;S1&#34;, by Server, descending, page 2 - tuwwelface"
    );
    let html = setup.page("/federation?q=S1&sort=-server", &cookie).await;
    assert!(html.contains("1 to 100 of 100"), "{html}");
    assert_eq!(first_cells(&html)[0], "s199.Example");
    assert!(html.contains("name=\"sort\" value=\"-server\""));

    let html = setup.page("/federation?q=nothing", &cookie).await;
    assert!(html.contains("<span>none</span>") && !html.contains("<tbody>"));
    let expected = format!("GET {DESTINATIONS}?{NO_LIMIT}");
    assert_eq!(setup.homeserver.take_requests(), [expected]);
}

#[tokio::test]
async fn each_list_finds_its_texts() {
    let (setup, cookie) = with_answers("Lounge").await;
    for (path, found, rows) in [
        ("/media", "ALICE", 1),
        ("/media", "lounge", 2),
        ("/directory", "LOUNGE", 2),
        ("/directory", "!a:", 1),
        ("/tasks", "redact", 1),
        ("/tasks", "T2", 1),
        ("/tasks", "@bob", 1),
        ("/tasks", "failed", 1),
    ] {
        let html = setup.page(&format!("{path}?q={found}"), &cookie).await;
        assert_eq!(first_cells(&html).len(), rows, "{path} {found}");
    }
}

#[tokio::test]
async fn tasks_are_always_asked_for_again() {
    let (setup, cookie) = with_answers("Text").await;
    // After the deletion of a room, it is asked whether the room is gone.
    let tasks = format!("GET {TASKS}?");
    let room = "GET /_synapse/admin/v1/rooms/%21a%3Aexample.org?".to_owned();
    for (path, expected) in [
        ("/tasks", vec![tasks.clone()]),
        ("/tasks", vec![tasks.clone()]),
        ("/tasks/t2", vec![tasks.clone(), room.clone()]),
        ("/tasks/t2", vec![tasks.clone(), room.clone()]),
    ] {
        setup.page(path, &cookie).await;
        assert_eq!(setup.homeserver.take_requests(), expected, "{path}");
    }
}

#[tokio::test]
async fn tokens_stay_out_of_addresses() {
    let (setup, cookie) = with_answers("abc123").await;
    let html = setup.page("/tokens?sort=used", &cookie).await;
    // Shown once, and sent back by the form next to it; in no address.
    assert_eq!(html.matches("abc123").count(), 2, "{html}");
    assert!(html.contains("<input type=\"hidden\" name=\"token\" value=\"abc123\">"));
    assert!(!title(&html).contains("abc123"));
    for part in html.split("href=\"").chain(html.split("action=\"")).skip(1) {
        let address = part.split('"').next().unwrap();
        assert!(!address.contains("abc123"), "{address}");
    }
    assert_eq!(first_cells(&html), ["endless", "abc123"]);
    assert!(!html.contains("name=\"q\""));
}

#[tokio::test]
async fn the_own_server_has_no_state() {
    let (setup, cookie) = with_answers("Text").await;
    for path in ["/federation/example.org", "/federation/example.org/rooms"] {
        let response = setup.get(path, &cookie).await;
        assert_eq!(response.status(), StatusCode::OK);
        let html = response.text().await.unwrap();
        assert!(html.contains("the server you are logged in to"), "{html}");
    }
    assert!(setup.homeserver.take_requests().is_empty());
}

#[tokio::test]
async fn unknown_servers_are_explained() {
    let (setup, cookie) = with_answers("Text").await;
    let html = setup.page("/federation/unknown.example", &cookie).await;
    assert!(html.contains("role=\"alert\""), "{html}");
    assert!(html.contains("Only servers that share a room with this one"));
}

#[tokio::test]
async fn shared_rooms_are_shown_without_their_names() {
    let (setup, cookie) = with_answers("Text").await;
    setup.homeserver.set(|state| {
        state.answers.remove("/_synapse/admin/v1/rooms");
    });
    let html = setup.page(&format!("{SERVER}/rooms"), &cookie).await;
    assert!(
        html.contains("names of the rooms could not be loaded"),
        "{html}"
    );
    assert!(html.contains("href=\"/rooms/%21a%3Aexample.org\""));
}

#[tokio::test]
async fn invalid_addresses_are_refused_without_asking_the_homeserver() {
    let (setup, cookie) = with_answers("Text").await;
    let mut bad = vec![
        "/federation/a%20b".to_owned(),
        "/federation/..%2Fx".to_owned(),
        "/federation/a%2Fb/rooms".to_owned(),
        "/federation/%3Cb%3E".to_owned(),
        format!("{SERVER}/rooms?sort=server"),
        format!("{SERVER}/rooms?page=0"),
        format!("/tasks/{}", "a".repeat(256)),
    ];
    for list in LISTS {
        bad.push(format!("{list}?page=0"));
        bad.push(format!("{list}?sort=other"));
        if list != "/tokens" {
            bad.push(format!("{list}?q={}", "a".repeat(256)));
        }
    }
    for path in bad {
        let status = setup.get(&path, &cookie).await.status();
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
    }
    for path in ["/federation/%FF", "/tasks/%FF", "/tokens/abc", "/reports/1"] {
        let status = setup.get(path, &cookie).await.status();
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
    assert!(setup.homeserver.take_requests().is_empty());
}

#[tokio::test]
async fn nothing_is_shown_without_a_session() {
    let (setup, _) = with_answers("Text").await;
    let shared = format!("{SERVER}/rooms");
    let others = [
        SERVER,
        &shared,
        "/federation/a%20b",
        "/tasks/t2",
        "/reports",
        "/media?page=0",
    ];
    for path in LISTS.into_iter().chain(others) {
        assert!(is_login_form(&setup.page(path, "").await), "{path}");
    }
    assert!(setup.homeserver.take_requests().is_empty());
}

#[tokio::test]
async fn failures_are_explained_and_not_kept() {
    let setup = Setup::with(|config| config.homeserver.timeout = Duration::from_secs(1)).await;
    let cookie = setup.login_admin().await;
    let shared = format!("{SERVER}/rooms");
    let mut paths = LISTS.to_vec();
    paths.extend([SERVER, &shared, "/tasks/t2"]);
    for (mode, expected) in [
        (Mode::Normal, "Not offered by this server"),
        (Mode::MissingFields, "Unexpected answer"),
        (Mode::NotJson, "Unexpected answer"),
        (Mode::Silent, "did not answer in time"),
    ] {
        setup.homeserver.set(|state| state.mode = mode);
        let pages = paths.iter().map(|path| setup.page(path, &cookie));
        for (path, html) in paths.iter().zip(join_all(pages).await) {
            assert!(html.contains(expected), "{path}: {html}");
            assert!(!html.contains("<b>"), "{path}");
        }
    }
    setup.homeserver.set(|state| {
        state.mode = Mode::Normal;
        state.answers.extend(answers("Text"));
    });
    for path in paths {
        let html = setup.page(path, &cookie).await;
        assert!(!html.contains("role=\"alert\""), "{path}: {html}");
    }
}
