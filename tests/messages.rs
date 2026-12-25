//! Messages and events of a room: what is shown, and what is logged.

mod common;

use std::io::{self, Write};
use std::sync::{Mutex, OnceLock};

use common::html::title;
use common::setup::Setup;
use serde_json::{Value, json};
use tracing_subscriber::filter::LevelFilter;

const SECRET: &str = "private words";

/// Everything logged by this test program.
static LOG: Mutex<Vec<u8>> = Mutex::new(Vec::new());

struct Log;

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        LOG.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Lines about shown content that mention `room`. Each test has its own room,
/// as all of them share the log.
fn shown(room: &str) -> Vec<String> {
    let log = String::from_utf8(LOG.lock().unwrap().clone()).unwrap();
    assert!(!log.contains(SECRET), "content in the log");
    let room = format!("room_id={room} ");
    let lines = log.lines();
    lines
        .filter(|line| line.contains(&room) && line.contains("content of"))
        .map(str::to_owned)
        .collect()
}

fn message(number: usize) -> Value {
    json!({
        "event_id": format!("$e{number}"), "type": "m.room.message",
        "sender": "@bob:example.org", "origin_server_ts": 1000 * number,
        "content": { "msgtype": "m.text", "body": format!("{SECRET} {number}\nsecond line") },
    })
}

/// A room named `!name:x` with this answer for its messages. Returns the
/// address of its page as the last value.
async fn with_events(name: &str, answer: Value) -> (Setup, String, String) {
    static START: OnceLock<()> = OnceLock::new();
    START.get_or_init(|| {
        tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(LevelFilter::DEBUG)
            .with_writer(|| Log)
            .init();
    });
    let setup = Setup::new().await;
    setup.homeserver.set(|state| {
        let path = format!("/_synapse/admin/v1/rooms/%21{name}%3Ax/messages");
        state.answers.insert(path, answer);
    });
    let cookie = setup.login_admin().await;
    (setup, cookie, format!("/rooms/%21{name}%3Ax"))
}

#[tokio::test]
async fn content_is_shown_only_on_request_and_logged() {
    let mut image = message(2);
    image["content"] = json!({ "msgtype": "m.image", "body": SECRET, "url": "mxc://x/file" });
    let state = json!({
        "event_id": "$s", "type": "m.room.topic", "state_key": "", "sender": "@bob:example.org",
        "content": { "topic": SECRET }, "unsigned": { "redacted_because": {} },
    });
    let list = json!({ "start": "9", "end": "5", "chunk": [message(1), image, state] });
    let (setup, cookie, room) = with_events("content", list).await;

    let hidden = setup.page(&format!("{room}/messages"), &cookie).await;
    for secret in [SECRET, "m.image", "mxc://", "second line"] {
        assert!(!hidden.contains(secret), "{hidden}");
    }
    for expected in [
        "m.room.topic",
        ">state<",
        ">redacted<",
        "@bob:example.org",
        "/event/%24e1\"",
    ] {
        assert!(hidden.contains(expected), "{expected}");
    }
    assert!(shown("!content:x").is_empty());

    let link = format!("{room}/messages?content=show");
    assert!(hidden.contains(&format!("<a href=\"{link}\">Show content</a>")));
    for times in 1..=2 {
        let html = setup.page(&link, &cookie).await;
        assert!(html.contains(&format!("{SECRET} 1\nsecond line")), "{html}");
        assert!(html.contains("href=\"/media/x/file\"") && html.contains("m.image"));
        let hide = format!("<a href=\"{room}/messages\">Hide content</a>");
        assert!(html.contains(&hide));
        assert_ne!(title(&html), title(&hidden));
        // Data from the cache are logged as well.
        let log = shown("!content:x");
        assert_eq!(log.len(), times);
        assert!(log[0].contains("@admin:example.org") && log[0].contains("events=3"));
        // The next part starts with hidden content again.
        let older = format!("<a href=\"{room}/messages?from=5\" rel=\"next\">");
        assert!(html.contains(&older));
    }
    assert_eq!(setup.homeserver.take_requests().len(), 1);

    // Only pages with content are kept off the disk of the browser.
    for (path, cache) in [
        (format!("{room}/messages"), "private, no-cache"),
        (link.clone(), "private, no-store"),
    ] {
        let response = setup.get(&path, &cookie).await;
        assert_eq!(response.headers()["cache-control"], cache, "{path}");
    }
}

#[tokio::test]
async fn failed_requests_are_not_logged_as_shown() {
    let (setup, cookie, _) = with_events("known", json!({ "chunk": [] })).await;
    let path = "/rooms/%21unknown%3Ax/messages?content=show";
    let html = setup.page(path, &cookie).await;
    assert!(html.contains("role=\"alert\""));
    assert!(shown("!unknown:x").is_empty());
}

/// Checks the links to other parts, given as "query|label".
fn assert_links(html: &str, path: &str, links: &[&str]) {
    let nav = html.split("aria-label=\"Parts\">").nth(1).unwrap();
    let nav = nav.split("</nav>").next().unwrap();
    assert_eq!(nav.matches("<a ").count(), links.len(), "{nav}");
    for link in links {
        let (query, label) = link.split_once('|').unwrap();
        let start = format!("href=\"{path}{query}\"");
        let end = format!(">{label}<");
        let mut found = nav.split("<a ");
        assert!(
            found.any(|a| a.starts_with(&start) && a.contains(&end)),
            "no {link}: {nav}"
        );
    }
}

#[tokio::test]
async fn parts_are_linked_in_both_directions() {
    let full: Vec<_> = (1..=100).map(message).collect();
    let list = json!({ "start": "9", "end": "-5&x", "chunk": full });
    let (setup, cookie, room) = with_events("parts", list).await;
    let api = "GET /_synapse/admin/v1/rooms/%21parts%3Ax/messages";
    let path = format!("{room}/messages");
    let mut titles = Vec::new();
    for (query, request, first, links) in [
        (
            "",
            "?dir=b&limit=100",
            "%24e1",
            &["?from=-5%26x|Older", "?dir=newer|Oldest"][..],
        ),
        (
            "?from=7",
            "?dir=b&limit=100&from=7",
            "%24e1",
            &[
                "|Newest",
                "?from=7&#38;dir=newer|Newer",
                "?from=-5%26x|Older",
                "?dir=newer|Oldest",
            ],
        ),
        (
            "?from=7&dir=newer",
            "?dir=f&limit=100&from=7",
            "%24e100",
            &[
                "|Newest",
                "?from=-5%26x&#38;dir=newer|Newer",
                "?from=7|Older",
                "?dir=newer|Oldest",
            ],
        ),
        (
            "?dir=newer",
            "?dir=f&limit=100",
            "%24e100",
            &["|Newest", "?from=-5%26x&#38;dir=newer|Newer"],
        ),
    ] {
        let html = setup.page(&format!("{path}{query}"), &cookie).await;
        let requests = setup.homeserver.take_requests();
        assert_eq!(requests, [format!("{api}{request}")]);
        assert_links(&html, &path, links);
        let body = html.split("<tbody>").nth(1).unwrap();
        let row = body.split("</tr>").next().unwrap();
        let expected = format!("/event/{first}\"");
        assert!(row.contains(&expected), "latest event not first: {row}");
        titles.push(title(&html).to_owned());
    }
    titles.sort();
    titles.dedup();
    assert_eq!(titles.len(), 4);
}

#[tokio::test]
async fn the_ends_of_the_messages_have_no_further_links() {
    let none = json!({ "chunk": [], "start": "1" });
    let (setup, cookie, room) = with_events("ends", none).await;
    let html = setup
        .page(&format!("{room}/messages?from=1"), &cookie)
        .await;
    assert!(html.contains("There are no events in this part"));
    assert!(!html.contains(">Older<"));
    let few = json!({ "chunk": [message(1)], "end": "2" });
    let (setup, cookie, room) = with_events("few", few).await;
    let html = setup
        .page(&format!("{room}/messages?dir=newer"), &cookie)
        .await;
    assert!(!html.contains(">Newer<") && html.contains(">Newest<"));
}

#[tokio::test]
async fn a_single_event_hides_its_content_too() {
    let (setup, cookie, room) = with_events("single", json!({})).await;
    let path = |id: &str| format!("/_synapse/admin/v1/fetch_event/%24{id}");
    let event = |room: Option<&str>| {
        json!({ "event": {
            "type": "m.room.message", "room_id": room, "sender": "@bob:other.example",
            "origin_server_ts": 1000, "content": { "body": SECRET }, "depth": 12345,
        } })
    };
    setup.homeserver.set(|state| {
        for (id, answer) in [
            ("own%2F1", event(Some("!single:x"))),
            ("first", event(None)),
            ("foreign", event(Some("!elsewhere:x"))),
            ("odd", json!({ "event": [1] })),
        ] {
            state.answers.insert(path(id), answer);
        }
    });
    for (number, id) in [(1, "own%2F1"), (2, "first")] {
        let page = format!("{room}/event/%24{id}");
        let hidden = setup.page(&page, &cookie).await;
        assert!(
            !hidden.contains(SECRET) && !hidden.contains("12345"),
            "{hidden}"
        );
        assert!(hidden.contains("href=\"/federation/other.example\""));
        assert_eq!(shown("!single:x").len(), number - 1);
        assert!(hidden.contains(&format!("<a href=\"{page}?content=show\">")));
        let html = setup.page(&format!("{page}?content=show"), &cookie).await;
        assert!(html.contains(SECRET) && html.contains("12345"));
        assert_ne!(title(&html), title(&hidden));
        assert_eq!(shown("!single:x").len(), number);
    }
    // The address names another room than the event does.
    let page = format!("{room}/event/%24foreign?content=show");
    let html = setup.page(&page, &cookie).await;
    assert!(html.contains("href=\"/rooms/%21elsewhere%3Ax\""));
    assert!(!html.contains(SECRET));
    assert_eq!(shown("!single:x").len(), 2);
    let html = setup.page(&format!("{room}/event/%24odd"), &cookie).await;
    assert!(html.contains("Unexpected answer"));
}

#[tokio::test]
async fn event_ids_in_shown_data_are_linked() {
    let reaction = json!({
        "event_id": "$r", "type": "m.reaction", "sender": "@bob:example.org",
        "content": { "m.relates_to": { "event_id": "$answered", "key": "$<b>not one" } },
    });
    let (setup, cookie, room) = with_events("links", json!({ "chunk": [reaction] })).await;
    let link = format!("href=\"{room}/event/%24answered\">$answered</a>");

    let hidden = setup.page(&format!("{room}/messages"), &cookie).await;
    assert!(!hidden.contains("answered"), "{hidden}");
    let html = setup
        .page(&format!("{room}/messages?content=show"), &cookie)
        .await;
    assert!(html.contains(&link), "{html}");
    assert!(!html.contains("<b>not one"), "{html}");
}
