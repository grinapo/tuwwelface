//! Room list and the pages of one room, against a fake homeserver.

mod common;

use std::collections::HashSet;
use std::time::Duration;

use common::homeserver::Mode;
use common::html::{HOSTILE, assert_harmless, first_cells, header, title};
use common::setup::{Setup, is_login_form};
use futures_util::future::join_all;
use reqwest::StatusCode;
use reqwest::header::LOCATION;
use serde_json::{Value, json};
use tuwwelface::view::rooms::RoomTab;

const LIST: &str = "/_synapse/admin/v1/rooms";
const ID: &str = "!a/b:example.org";
/// Page of the room.
const ROOM: &str = "/rooms/%21a%2Fb%3Aexample.org";
/// The room at the homeserver.
const API: &str = "/_synapse/admin/v1/rooms/%21a%2Fb%3Aexample.org";
const API_MEDIA: &str = "/_synapse/admin/v1/room/%21a%2Fb%3Aexample.org/media";
/// Asks for all rooms.
const COMPLETE: &str = "from=0&limit=9007199254740991";

/// Answers in which every text chosen by users is `text`.
fn answers(text: &str) -> Vec<(String, Value)> {
    let entry = json!({
        "room_id": ID, "name": text, "canonical_alias": text, "joined_members": 12,
        "joined_local_members": 3, "version": text, "creator": "@alice:example.org",
        "encryption": text, "federatable": false, "public": true, "join_rules": text,
        "guest_access": text, "history_visibility": text, "state_events": 40,
        "room_type": "m.space",
    });
    let mut details = entry.clone();
    for (name, value) in [
        ("topic", json!(text)),
        ("avatar", json!(format!("mxc://example.org/{text}"))),
        ("joined_local_devices", json!(5)),
        ("forgotten", json!(false)),
        ("tombstoned", json!(true)),
        ("replacement_room", json!("!new:x")),
        ("future", json!({})),
    ] {
        details[name] = value;
    }
    let odd = json!({ "room_id": text });
    let event = json!({
        "event_id": "$e/1", "type": text, "sender": "@bob:other.example", "state_key": text,
        "origin_server_ts": 1_769_890_443_000_u64, "content": { text: text },
    });
    let bare = json!({ "type": "m.room.create" });
    vec![
        (
            LIST.to_owned(),
            json!({ "rooms": [entry, odd], "offset": 0, "total_rooms": 250 }),
        ),
        (API.to_owned(), details),
        (
            format!("{API}/block"),
            json!({ "block": true, "user_id": "@admin:example.org" }),
        ),
        (
            format!("{API}/members"),
            json!({ "members": ["@alice:example.org", "@bob:other.example", text], "total": 3 }),
        ),
        (format!("{API}/state"), json!({ "state": [event, bare] })),
        (
            format!("{API}/messages"),
            json!({ "start": "9", "chunk": [event, bare] }),
        ),
        (
            API_MEDIA.to_owned(),
            json!({
                "local": ["mxc://example.org/f", "mxc://example.org/f"],
                "remote": ["mxc://other.example/g", text],
            }),
        ),
        (
            format!("{API}/hierarchy"),
            json!({ "next_batch": "1_2&3", "rooms": [
                { "room_id": ID, "name": text, "num_joined_members": 1, "children_state": [
                    { "type": "m.space.child", "state_key": "!child:x", "content": {} },
                    { "type": "m.space.child", "state_key": text, "content": {} },
                ] },
                { "room_id": "!child:x", "name": "Child", "children_state": [] },
            ] }),
        ),
        (
            format!("{API}/forward_extremities"),
            json!({ "count": 2, "results": [
                { "event_id": "$e/1", "state_group": 7, "depth": 100, "received_ts": 1000 },
                { "event_id": text, "state_group": null, "depth": 9, "received_ts": 0 },
            ] }),
        ),
    ]
}

async fn with_room(text: &str) -> (Setup, String) {
    let setup = Setup::new().await;
    setup
        .homeserver
        .set(|state| state.answers.extend(answers(text)));
    let cookie = setup.login_admin().await;
    (setup, cookie)
}

fn tab_path(tab: RoomTab) -> String {
    tab.address(ID)
}

#[tokio::test]
async fn the_list_links_to_rooms() {
    let (setup, cookie) = with_room("Lounge").await;
    let html = setup.page("/rooms", &cookie).await;
    assert_eq!(title(&html), "Rooms - tuwwelface");
    let link = format!("<a href=\"{ROOM}\">{ID}</a>");
    for expected in [
        link.as_str(),
        "<bdi>Lounge</bdi>",
        ">12<",
        ">40<",
        ">space<",
        ">encrypted<",
        ">in directory<",
        ">not federated<",
        "1 to 2 of 250",
        "href=\"/rooms?page=3\"",
    ] {
        assert!(html.contains(expected), "{expected}");
    }
    let expected = format!("GET {LIST}?from=0&limit=100");
    assert_eq!(setup.homeserver.take_requests(), [expected]);
}

#[tokio::test]
async fn filters_and_orders_reach_the_homeserver() {
    let (setup, cookie) = with_room("Lounge").await;
    for (query, expected) in [
        ("?q=+a%26b+&page=2", "from=100&limit=100&search_term=a%26b"),
        ("?show=published", "from=0&limit=100&public_rooms=true"),
        ("?show=empty", "from=0&limit=100&empty_rooms=true"),
        ("?show=used", "from=0&limit=100&empty_rooms=false"),
        (
            "?sort=members",
            "from=0&limit=100&order_by=joined_members&dir=f",
        ),
        (
            "?sort=-local",
            "from=0&limit=100&order_by=joined_local_members&dir=b",
        ),
        (
            "?sort=events",
            "from=0&limit=100&order_by=state_events&dir=f",
        ),
        ("?sort=-name", COMPLETE),
    ] {
        setup.page(&format!("/rooms{query}"), &cookie).await;
        let requests = setup.homeserver.take_requests();
        assert_eq!(requests, [format!("GET {LIST}?{expected}")], "{query}");
    }
    let path = "/rooms?q=x&show=empty&sort=-members&page=2";
    let html = setup.page(path, &cookie).await;
    assert_eq!(
        title(&html),
        "Rooms without local members matching &#34;x&#34;, by Members, descending, page 2 \
         - tuwwelface"
    );
    assert!(html.contains("<option value=\"empty\" selected>"));
    assert!(html.contains("<input type=\"hidden\" name=\"sort\" value=\"-members\">"));
    assert_eq!(header(&html, "Members").0, "/rooms?q=x&show=empty");
}

#[tokio::test]
async fn unnamed_rooms_come_last_and_one_request_is_enough() {
    let setup = Setup::new().await;
    let rooms = [
        ("!1:x", None),
        ("!2:x", Some("beta")),
        ("!3:x", Some("Alpha")),
    ]
    .map(|(id, name)| json!({ "room_id": id, "name": name }));
    let list = json!({ "rooms": rooms, "total_rooms": 3 });
    setup.homeserver.set(|state| {
        state.answers.insert(LIST.to_owned(), list);
    });
    let cookie = setup.login_admin().await;
    for (sort, expected) in [
        ("name", ["!3:x", "!2:x", "!1:x"]),
        ("-name", ["!2:x", "!3:x", "!1:x"]),
        ("id", ["!1:x", "!2:x", "!3:x"]),
    ] {
        let html = setup.page(&format!("/rooms?sort={sort}"), &cookie).await;
        let places = expected.map(|id| html.find(&format!(">{id}<")).expect(id));
        assert!(places.is_sorted(), "{sort}: {places:?}");
    }
    assert_eq!(setup.homeserver.take_requests().len(), 1);
}

#[tokio::test]
async fn searching_for_an_id_leads_to_the_room() {
    let (setup, cookie) = with_room("Lounge").await;
    let response = setup.get("/rooms?q=+%21a/B%3Aexample.org", &cookie).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let expected = "/rooms/%21a%2FB%3Aexample.org";
    assert_eq!(response.headers()[LOCATION], expected);
    let page = setup.page("/rooms?q=%21a%3Ax", "").await;
    assert!(is_login_form(&page));
    assert!(setup.homeserver.take_requests().is_empty());
}

#[tokio::test]
async fn invalid_addresses_are_refused_without_asking_the_homeserver() {
    let (setup, cookie) = with_room("Lounge").await;
    let bad = [
        "/rooms?page=0".to_owned(),
        "/rooms?show=other".to_owned(),
        "/rooms?sort=creator".to_owned(),
        format!("/rooms?q={}", "a".repeat(256)),
        "/rooms/a".to_owned(),
        "/rooms/%21".to_owned(),
        "/rooms/%23alias%3Ax".to_owned(),
        "/rooms/%21a%0A/state".to_owned(),
        format!("{ROOM}/members?sort=other"),
        format!("{ROOM}/members?show=other"),
        format!("{ROOM}/members?show=local&sort=other"),
        format!("{ROOM}/state?page=-1"),
        format!("{ROOM}/messages?dir=b"),
        format!("{ROOM}/messages?content=yes"),
        format!("{ROOM}/messages?from={}", "1".repeat(8001)),
        format!("{ROOM}/event/abc"),
        format!("{ROOM}/event/%24"),
        format!("{ROOM}/event/%24a%20b"),
        format!("{ROOM}/event/%24a?content=yes"),
        "/rooms/a/event/%24a".to_owned(),
    ];
    for path in bad {
        let status = setup.get(&path, &cookie).await.status();
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
    }
    for path in [
        format!("{ROOM}/nothing"),
        format!("{ROOM}/overview"),
        format!("{ROOM}/state/x"),
        format!("{ROOM}/event"),
        "/rooms/%FF".to_owned(),
        "/rooms/%FF/event/%24a".to_owned(),
    ] {
        let status = setup.get(&path, &cookie).await.status();
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
    assert!(setup.homeserver.take_requests().is_empty());
}

#[tokio::test]
async fn every_tab_shows_its_data() {
    let (setup, cookie) = with_room("Text").await;
    let mut titles = HashSet::new();
    for (tab, expected) in [
        (
            RoomTab::Overview,
            &[
                "12, of which 3 from this server with 5 devices",
                "href=\"/media/example.org/Text\"",
                "yes, by <a class=\"id\" href=\"/rooms/%21new%3Ax\"",
                "yes, by <a class=\"id\" href=\"/users/%40admin%3Aexample.org\"",
                "href=\"/users/%40alice%3Aexample.org\"",
            ][..],
        ),
        (
            RoomTab::Members,
            &[
                "href=\"/users/%40alice%3Aexample.org\"",
                "href=\"/federation/other.example\"",
                "1 to 3 of 3",
            ],
        ),
        (
            RoomTab::State,
            &[
                "2026-01-31 20:14:03 UTC",
                "m.room.create",
                "href=\"/rooms/%21a%2Fb%3Aexample.org/event/%24e%2F1\"",
            ],
        ),
        (RoomTab::Messages, &["Show content", "m.room.create"]),
        (
            RoomTab::Media,
            &["href=\"/media/other.example/g\"", "1 to 3 of 3"],
        ),
        (
            RoomTab::Hierarchy,
            &[
                "<bdi>Child</bdi> <a class=\"id\" href=\"/rooms/%21child%3Ax\"",
                "/hierarchy?from=1_2%263\" rel=\"next\"",
            ],
        ),
        (
            RoomTab::Extremities,
            &["/event/%24e%2F1\"", ">100<", ">not known<"],
        ),
    ] {
        let path = tab_path(tab);
        let html = setup.page(&path, &cookie).await;
        assert!(!html.contains("role=\"alert\""), "{path}: {html}");
        for expected in expected {
            assert!(html.contains(expected), "{path} lacks {expected}: {html}");
        }
        let current = format!("<a href=\"{path}\" aria-current=\"page\">");
        assert!(html.contains(&current));
        assert!(html.contains("<a href=\"/rooms\">Rooms</a>"));
        assert!(title(&html).starts_with(tab.label()) && title(&html).contains(ID));
        assert!(titles.insert(title(&html).to_owned()), "{path}: same title");
    }
    let html = setup.page(ROOM, &cookie).await;
    let expected = format!("Overview - Text ({ID}) - Rooms - tuwwelface");
    assert_eq!(title(&html), expected);
}

#[tokio::test]
async fn hostile_texts_are_shown_safely() {
    let (setup, cookie) = with_room(HOSTILE).await;
    let tabs = RoomTab::ALL.map(tab_path);
    let others = ["/rooms".to_owned(), format!("{ROOM}/messages?content=show")];
    // The second round has the name in title and heading.
    for path in others.iter().chain(&tabs).chain(&tabs) {
        let html = setup.page(path, &cookie).await;
        assert!(!html.contains("role=\"alert\""), "{path}: {html}");
        assert_harmless(path, &html);
    }
}

#[tokio::test]
async fn tables_are_sorted_and_divided_here() {
    let setup = Setup::new().await;
    let members: Vec<_> = (0..230).map(|n| format!("@u{n:03}:x")).collect();
    setup.homeserver.set(|state| {
        let answer = json!({ "members": members, "total": 230 });
        state.answers.insert(format!("{API}/members"), answer);
    });
    let cookie = setup.login_admin().await;
    let path = format!("{ROOM}/members?sort=-id&page=3");
    let html = setup.page(&path, &cookie).await;
    let cells = first_cells(&html);
    assert_eq!(
        (cells.len(), cells[0], cells[29]),
        (30, "@u029:x", "@u000:x")
    );
    assert!(html.contains("201 to 230 of 230"));
    assert!(html.contains("?sort=-id&#38;page=2\" rel=\"prev\""));
    let expected = format!("{ROOM}/members?sort=server");
    assert_eq!(header(&html, "Server").0, expected);
    assert_eq!(setup.homeserver.take_requests().len(), 1);
}

#[tokio::test]
async fn members_can_be_limited_to_local_ones() {
    let setup = Setup::new().await;
    let mut members: Vec<_> = (0..130).map(|n| format!("@u{n:03}:example.org")).collect();
    // None of these belongs to example.org.
    members.extend(
        [
            "@a:other.example",
            "@b:sub.example.org",
            "@c:example.org.evil.example",
            "@example.org:other.example",
            "@d:example.org:8448",
            "example.org",
            "",
        ]
        .map(str::to_owned),
    );
    setup.homeserver.set(|state| {
        let answer = json!({ "members": members, "total": members.len() });
        state.answers.insert(format!("{API}/members"), answer);
    });
    let cookie = setup.login_admin().await;
    let path = format!("{ROOM}/members");

    let html = setup
        .page(&format!("{path}?sort=-id&page=2"), &cookie)
        .await;
    assert!(html.contains("101 to 137 of 137"), "{html}");
    let switch = format!("<a href=\"{path}?show=local&#38;sort=-id\">Show local members only</a>");
    assert!(html.contains(&switch), "{html}");

    let html = setup
        .page(&format!("{path}?show=local&sort=-id"), &cookie)
        .await;
    assert!(title(&html).starts_with("Local members, by User ID, descending - "));
    assert!(html.contains("1 to 100 of 130"), "{html}");
    assert_eq!(first_cells(&html)[0], "@u129:example.org");
    assert!(html.contains("?show=local&#38;sort=-id&#38;page=2\" rel=\"next\""));
    let expected = format!("{path}?show=local&sort=server");
    assert_eq!(header(&html, "Server").0, expected);
    let switch = format!("<a href=\"{path}?sort=-id\">Show all members</a>");
    assert!(html.contains(&switch), "{html}");

    let html = setup
        .page(&format!("{path}?show=local&page=2"), &cookie)
        .await;
    let cells = first_cells(&html);
    assert_eq!((cells.len(), cells[29]), (30, "@u129:example.org"));
    // All views are made from the same answer.
    assert_eq!(setup.homeserver.take_requests().len(), 1);
}

#[tokio::test]
async fn a_room_without_local_members_can_show_all() {
    let setup = Setup::new().await;
    setup.homeserver.set(|state| {
        let answer = json!({ "members": ["@a:other.example"], "total": 1 });
        state.answers.insert(format!("{API}/members"), answer);
    });
    let cookie = setup.login_admin().await;
    let path = format!("{ROOM}/members?show=local");
    let html = setup.page(&path, &cookie).await;
    assert!(html.contains("<span>none</span>") && !html.contains("<tbody>"));
    assert!(html.contains(">Show all members</a>"), "{html}");
}

#[tokio::test]
async fn every_column_can_be_sorted() {
    let (setup, cookie) = with_room(HOSTILE).await;
    let tabs = [
        RoomTab::Members,
        RoomTab::State,
        RoomTab::Media,
        RoomTab::Extremities,
    ];
    for path in ["/rooms".to_owned()].into_iter().chain(tabs.map(tab_path)) {
        let html = setup.page(&path, &cookie).await;
        let rows = first_cells(&html).len();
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
async fn an_unknown_block_state_does_not_hide_the_room() {
    let (setup, cookie) = with_room("Lounge").await;
    setup.homeserver.set(|state| {
        state.answers.remove(&format!("{API}/block"));
    });
    let html = setup.page(ROOM, &cookie).await;
    let expected = "not known: HTTP 404 Not Found, M_UNRECOGNIZED";
    assert!(html.contains(expected), "{html}");
    assert!(html.contains("<bdi>Lounge</bdi>") && !html.contains("<b>"));
}

#[tokio::test]
async fn parts_of_a_hierarchy_are_kept_apart() {
    let (setup, cookie) = with_room("Space").await;
    let first = setup.page(&tab_path(RoomTab::Hierarchy), &cookie).await;
    let path = format!("{ROOM}/hierarchy?from=1_2%263");
    let next = setup.page(&path, &cookie).await;
    assert_ne!(title(&first), title(&next));
    assert!(next.contains(&format!("<a href=\"{ROOM}/hierarchy\">First</a>")));
    let expected = [
        format!("GET {API}/hierarchy?"),
        format!("GET {API}/hierarchy?from=1_2%263"),
    ];
    assert_eq!(setup.homeserver.take_requests(), expected);
}

#[tokio::test]
async fn nothing_is_shown_without_a_session() {
    let (setup, _) = with_room("Lounge").await;
    let others = [
        "/rooms",
        "/rooms?page=0",
        "/rooms/x",
        "/rooms/%21a/messages?content=show",
        "/rooms/%21a/event/%24a?content=show",
    ];
    let tabs = RoomTab::ALL.map(tab_path);
    for path in tabs.iter().map(String::as_str).chain(others) {
        assert!(is_login_form(&setup.page(path, "").await), "{path}");
    }
    assert!(setup.homeserver.take_requests().is_empty());
}

#[tokio::test]
async fn failures_are_explained_and_not_kept() {
    let setup = Setup::with(|config| config.homeserver.timeout = Duration::from_secs(1)).await;
    let cookie = setup.login_admin().await;
    let mut paths = RoomTab::ALL.map(tab_path).to_vec();
    paths.extend(["/rooms".to_owned(), format!("{ROOM}/event/%24a")]);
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
}

#[tokio::test]
async fn pages_of_a_user_show_the_names_of_rooms() {
    let (setup, cookie) = with_room("Lounge").await;
    let user = "/_synapse/admin/v1/users/%40alice%3Aexample.org";
    setup.homeserver.set(|state| {
        let rooms = json!({ "joined_rooms": [ID, "!other:x"] });
        state.answers.insert(format!("{user}/joined_rooms"), rooms);
        let memberships = json!({ "memberships": { ID: "ban" } });
        let path = format!("{user}/memberships");
        state.answers.insert(path, memberships);
    });
    let named = format!("<td><bdi>Lounge</bdi></td>\n<td><a class=\"id\" href=\"{ROOM}\">{ID}</a>");
    for tab in ["rooms", "memberships"] {
        let path = format!("/users/%40alice%3Aexample.org/{tab}");
        let html = setup.page(&path, &cookie).await;
        assert!(html.contains(&named), "{tab}: {html}");
        assert!(!html.contains("names of the rooms could not"));
    }
    let requests = setup.homeserver.take_requests();
    let all = format!("GET {LIST}?{COMPLETE}");
    let lists = requests.iter().filter(|request| **request == all);
    assert_eq!((requests.len(), lists.count()), (3, 1), "{requests:?}");

    // Without the names, the rest is still shown.
    setup.homeserver.set(|state| {
        state.answers.remove(LIST);
    });
    let other = setup.login_admin().await;
    let path = "/users/%40alice%3Aexample.org/rooms";
    let html = setup.page(path, &other).await;
    assert!(html.contains("names of the rooms could not be loaded: HTTP 404"));
    assert!(html.contains(&format!("<td></td>\n<td><a class=\"id\" href=\"{ROOM}\">")));
}

#[tokio::test]
async fn a_refused_hierarchy_is_explained() {
    let (setup, cookie) = with_room("Space").await;
    let path = format!("{API}/hierarchy");
    setup.homeserver.set(|state| {
        state.missing.insert(path.clone());
    });
    let html = setup.page(&tab_path(RoomTab::Hierarchy), &cookie).await;
    assert!(
        html.contains("only for rooms in which it has members"),
        "{html}"
    );
    assert!(!html.contains("role=\"alert\""), "{html}");
}

#[tokio::test]
async fn spaces_are_picked_from_the_complete_list() {
    let setup = Setup::new().await;
    // 101 spaces, so that there is a second page, among other rooms.
    let mut rooms: Vec<_> = (100..201)
        .map(|n| json!({ "room_id": format!("!{n}:x"), "name": format!("s{n}"), "room_type": "m.space" }))
        .collect();
    rooms.push(json!({ "room_id": "!plain:x", "name": "plain" }));
    rooms.push(json!({ "room_id": "!other:x", "room_type": "org.example.space" }));
    let list = json!({ "rooms": rooms, "total_rooms": 103 });
    setup.homeserver.set(|state| {
        state.answers.insert(LIST.to_owned(), list);
    });
    let cookie = setup.login_admin().await;

    let html = setup.page("/rooms?show=spaces", &cookie).await;
    assert_eq!(title(&html), "Spaces - tuwwelface");
    assert!(html.contains("<option value=\"spaces\" selected>"));
    assert!(html.contains("1 to 100 of 101"));
    assert!(!html.contains(">!plain:x<") && !html.contains(">!other:x<"));
    let expected = format!("GET {LIST}?{COMPLETE}");
    assert_eq!(setup.homeserver.take_requests(), [expected]);

    // The next page needs no further request.
    let html = setup.page("/rooms?show=spaces&page=2", &cookie).await;
    assert!(html.contains(">!200:x<") && !html.contains(">!100:x<"));
    assert!(html.contains("101 to 101 of 101"));
    assert!(setup.homeserver.take_requests().is_empty());

    // Sorted here, and searched and sorted by the homeserver.
    let html = setup.page("/rooms?show=spaces&sort=-name", &cookie).await;
    assert!(html.find(">!200:x<").unwrap() < html.find(">!199:x<").unwrap());
    assert!(!html.contains(">!plain:x<"));
    setup.homeserver.take_requests();
    setup
        .page("/rooms?show=spaces&q=s&sort=members&page=2", &cookie)
        .await;
    let expected = format!("GET {LIST}?{COMPLETE}&order_by=joined_members&dir=f&search_term=s");
    assert_eq!(setup.homeserver.take_requests(), [expected]);
}

#[tokio::test]
async fn a_list_without_spaces_is_empty() {
    let setup = Setup::new().await;
    let list = json!({ "rooms": [{ "room_id": "!plain:x" }], "total_rooms": 1 });
    setup.homeserver.set(|state| {
        state.answers.insert(LIST.to_owned(), list);
    });
    let cookie = setup.login_admin().await;
    for path in ["/rooms?show=spaces", "/rooms?show=spaces&page=9"] {
        let html = setup.page(path, &cookie).await;
        assert!(!html.contains(">!plain:x<"), "{path}");
        assert!(!html.contains("<table>"), "{path}");
    }
}
