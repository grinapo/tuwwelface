//! User list and the pages of one user, against a fake homeserver.

mod common;

use std::collections::HashSet;
use std::time::Duration;

use common::client;
use common::homeserver::{ADMIN, ADMIN_TOKEN, Mode};
use common::html::{HOSTILE, assert_harmless, first_cells, header, title};
use common::setup::{Setup, is_login_form, token};
use reqwest::StatusCode;
use reqwest::header::{CACHE_CONTROL, COOKIE, LOCATION, ORIGIN};
use serde_json::{Value, json};
use tuwwelface::view::users::UserTab;

const LIST: &str = "/_synapse/admin/v3/users";
/// Page of @alice:example.org.
const ALICE: &str = "/users/%40alice%3Aexample.org";
/// Paths at the homeserver for one user, given in encoded form.
fn api(user: &str) -> [(UserTab, String); 8] {
    let v1 = format!("/_synapse/admin/v1/users/{user}");
    let v2 = format!("/_synapse/admin/v2/users/{user}");
    [
        (UserTab::Account, v2.clone()),
        (
            UserTab::Connections,
            format!("/_synapse/admin/v1/whois/{user}"),
        ),
        (UserTab::Devices, format!("{v2}/devices")),
        (UserTab::Rooms, format!("{v1}/joined_rooms")),
        (UserTab::Memberships, format!("{v1}/memberships")),
        (UserTab::Media, format!("{v1}/media")),
        (UserTab::Pushers, format!("{v1}/pushers")),
        (UserTab::AccountData, format!("{v1}/accountdata")),
    ]
}

/// Answers in which every text chosen by users is `text`.
fn answers(text: &str) -> [Value; 8] {
    [
        json!({
            "name": "@alice:example.org", "displayname": text, "admin": false,
            "avatar_url": format!("mxc://example.org/{text}"), "deactivated": false,
            "locked": true, "suspended": false, "creation_ts": 0,
            "last_seen_ts": 1_769_890_443_000_u64,
            "threepids": [{
                "medium": "email", "address": text, "validated_at": 1000, "added_at": 0,
            }],
            "future": {},
        }),
        json!({ "user_id": "@alice:example.org", "devices": { "": { "sessions": [
            { "connections": [{ "ip": text, "last_seen": 1000, "user_agent": null }] },
            { "connections": [{ "ip": null, "last_seen": null }] },
        ] } } }),
        json!({ "total": 2, "devices": [
            { "device_id": text, "display_name": text, "last_seen_ip": text,
              "last_seen_ts": 1000, "user_id": "@alice:example.org", "dehydrated": true },
            { "device_id": "PLAIN", "display_name": null, "last_seen_ip": null,
              "last_seen_ts": null },
        ] }),
        json!({ "joined_rooms": ["!a/b:example.org", text], "total": 2 }),
        json!({ "memberships": { "!left:example.org": "leave", "!in:x": "join", text: text } }),
        json!({ "total": 250, "next_token": 100, "media": [
            { "media_id": text, "media_type": text, "media_length": 1536, "upload_name": text,
              "created_ts": 1000, "last_access_ts": 0, "safe_from_quarantine": false },
            { "media_id": "plain", "media_length": null },
        ] }),
        json!({ "total": 1, "pushers": [{
            "app_display_name": text, "app_id": text, "device_display_name": text,
            "kind": text, "lang": text, "profile_tag": "", "pushkey": text, "enabled": true,
            "device_id": null, "data": { "url": text },
        }] }),
        json!({ "account_data": {
            "global": { text: { text: [text] }, "m.direct": {} },
            "rooms": { text: { text: text } },
        } }),
    ]
}

/// A service with one user, whose texts are all `text`, and a login.
async fn with_user(text: &str) -> (Setup, String) {
    let setup = Setup::new().await;
    let entry = json!({
        "name": "@alice:example.org", "displayname": text, "admin": true, "locked": true,
        "deactivated": false, "is_guest": false, "last_seen_ts": null, "creation_ts": 0,
    });
    let odd = json!({
        "name": text, "displayname": null, "deactivated": true, "erased": true,
        "last_seen_ts": 1_769_890_443_000_u64,
    });
    setup.homeserver.set(|state| {
        let list = json!({ "users": [entry, odd], "total": 250, "next_token": "100" });
        state.answers.insert(LIST.to_owned(), list);
        for ((_, path), answer) in api("%40alice%3Aexample.org").into_iter().zip(answers(text)) {
            state.answers.insert(path, answer);
        }
    });
    let cookie = setup.login_admin().await;
    (setup, cookie)
}

fn tab_path(tab: UserTab) -> String {
    tab.address("@alice:example.org")
}

#[tokio::test]
async fn the_list_links_to_users() {
    let (setup, cookie) = with_user("Alice").await;
    let html = setup.page("/users", &cookie).await;
    assert_eq!(title(&html), "Users - tuwwelface");
    assert!(html.contains(&format!("<a href=\"{ALICE}\">@alice:example.org</a>")));
    for expected in [
        "<bdi>Alice</bdi>",
        ">administrator<",
        ">locked<",
        ">deactivated<",
        ">erased<",
        ">never<",
        "2026-01-31 20:14:03 UTC",
    ] {
        assert!(html.contains(expected), "{expected}");
    }
    assert!(!html.contains("1970"), "a placeholder is shown as a time");
    assert!(html.contains("1 to 2 of 250"));
    let expected = format!("GET {LIST}?locked=true&from=0&limit=100&dir=f");
    assert_eq!(setup.homeserver.take_requests(), [expected]);
}

#[tokio::test]
async fn filters_are_kept_in_addresses_and_titles() {
    let (setup, cookie) = with_user("Alice").await;
    let path = "/users?q=+b%26c%3D%22+&show=admins&sort=-id&page=2";
    let html = setup.page(path, &cookie).await;
    assert_eq!(
        title(&html),
        "Administrators matching &#34;b&#38;c=&#34;&#34;, by User ID, descending, page 2 - tuwwelface"
    );
    let link = "/users?q=b%26c%3D%22&#38;show=admins&#38;sort=-id";
    assert!(html.contains(&format!("<a href=\"{link}\">First</a>")));
    assert!(html.contains(&format!("<a href=\"{link}&#38;page=3\" rel=\"next\">")));
    assert!(html.contains("value=\"b&#38;c=&#34;\""));
    assert!(html.contains("<option value=\"admins\" selected>"));
    let query = "locked=true&from=100&limit=100&dir=b&name=b%26c%3D%22&admins=true";
    let requests = setup.homeserver.take_requests();
    assert_eq!(requests, [format!("GET {LIST}?{query}")]);

    setup.page("/users?show=deactivated", &cookie).await;
    setup.page("/users?show=active&q=%40al", &cookie).await;
    let requests = setup.homeserver.take_requests();
    assert!(requests[0].ends_with("&deactivated=true"));
    assert!(requests[1].ends_with("&user_id=%40al&deactivated=false"));
}

#[tokio::test]
async fn invalid_addresses_are_refused_without_asking_the_homeserver() {
    let (setup, cookie) = with_user("Alice").await;
    let long = format!("/users?q={}", "a".repeat(256));
    let media = format!("{ALICE}/media?sort=other");
    for path in [
        "/users?page=0",
        "/users?page=-1",
        "/users?page=99999999999",
        "/users?show=other",
        "/users?sort=other",
        &long,
        &media,
        "/users/alice",
        "/users/%40alice",
        "/users/%21room%3Aexample.org",
        "/users/%40a%0A%3Aexample.org",
        "/users/%40a%3Aexample.org%2F..%2Fx/devices",
    ] {
        let response = setup.get(path, &cookie).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{path}");
    }
    let unknown = [
        format!("{ALICE}/nothing"),
        format!("{ALICE}/account"),
        format!("{ALICE}/devices/x"),
        format!("{ALICE}/"),
        "/users/%FF".to_owned(),
        "/users/%FF/devices".to_owned(),
        "/nothing/x".to_owned(),
    ];
    for path in unknown {
        let response = setup.get(&path, &cookie).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
    }
    assert!(setup.homeserver.take_requests().is_empty());
}

#[tokio::test]
async fn every_tab_shows_its_data() {
    let (setup, cookie) = with_user("Text").await;
    let mut titles = HashSet::new();
    for (tab, expected) in [
        (
            UserTab::Account,
            &[
                "2026-01-31 20:14:03 UTC",
                "href=\"/media/example.org/Text\"",
            ][..],
        ),
        (UserTab::Identity, &["email", "1970-01-01 00:00:01 UTC"]),
        (UserTab::Connections, &[">Text<", ">not known<"]),
        (UserTab::Devices, &["dehydrated", "PLAIN"]),
        (UserTab::Rooms, &["href=\"/rooms/%21a%2Fb%3Aexample.org\""]),
        (
            UserTab::Memberships,
            &["Joined (1)", "Left (1)", "Text (1)", "/rooms/%21in%3Ax"],
        ),
        (
            UserTab::Media,
            &["1.5 KiB", "1 to 2 of 250", "/media/example.org/plain"],
        ),
        (UserTab::Pushers, &["\u{22}url\u{22}"]),
        (
            UserTab::AccountData,
            &[
                "<summary class=\"id\">m.direct</summary>",
                "href=\"/rooms/Text\"",
            ],
        ),
    ] {
        let path = tab_path(tab);
        let html = setup.page(&path, &cookie).await;
        assert!(!html.contains("role=\"alert\""), "{path}: {html}");
        for expected in expected {
            let expected = expected.replace('"', "&#34;");
            let html = html.replace('"', "&#34;");
            assert!(html.contains(&expected), "{path} lacks {expected}: {html}");
        }
        let current = format!(
            "<a href=\"{path}\" aria-current=\"page\">{}</a>",
            tab.label()
        );
        assert!(html.contains(&current));
        assert!(html.contains("<a href=\"/users\">Users</a>"));
        assert!(title(&html).starts_with(tab.label()));
        assert!(title(&html).contains("@alice:example.org"));
        assert!(titles.insert(title(&html).to_owned()), "{path}: same title");
    }
    let account = setup.page(ALICE, &cookie).await;
    assert!(account.contains("not provided by the server"));
}

#[tokio::test]
async fn hostile_texts_are_shown_safely() {
    let (setup, cookie) = with_user(HOSTILE).await;
    let tabs = UserTab::ALL.map(tab_path);
    // The second round uses cached data, and the name in title and heading.
    for path in ["/users".to_owned()].iter().chain(&tabs).chain(&tabs) {
        let html = setup.page(path, &cookie).await;
        assert!(!html.contains("role=\"alert\""), "{path}: {html}");
        assert_harmless(path, &html);
    }
}

#[tokio::test]
async fn unusual_user_ids_reach_the_homeserver_unchanged() {
    let setup = Setup::new().await;
    let id = "@a/../b?c#d%2F&e:example.org";
    let encoded = "%40a%2F..%2Fb%3Fc%23d%252F%26e%3Aexample.org";
    let [(_, account), ..] = api(encoded);
    setup.homeserver.set(|state| {
        let list = json!({ "users": [{ "name": id }], "total": 1 });
        state.answers.insert(LIST.to_owned(), list);
        state.answers.insert(account.clone(), json!({ "name": id }));
    });
    let cookie = setup.login_admin().await;
    let html = setup.page("/users", &cookie).await;
    let link = format!("/users/{encoded}");
    assert!(html.contains(&format!("href=\"{link}\"")));
    setup.homeserver.take_requests();
    let html = setup.page(&link, &cookie).await;
    assert!(html.contains("@a/../b?c#d%2F&#38;e:example.org"), "{html}");
    assert_eq!(
        setup.homeserver.take_requests(),
        [format!("GET {account}?")]
    );
}

#[tokio::test]
async fn answers_are_reused_until_refreshed() {
    let (setup, cookie) = with_user("Alice").await;
    let requests = || setup.homeserver.take_requests().len();
    let updated = |html: &str| {
        let (_, rest) = html.split_once("class=\"updated\">").unwrap();
        rest.split_once('<').unwrap().0.to_owned()
    };
    setup.page(ALICE, &cookie).await;
    let first = setup.page(ALICE, &cookie).await;
    assert!(title(&first).starts_with("Account - Alice (@alice:example.org) - Users"));
    setup.page(&format!("{ALICE}/identity"), &cookie).await;
    assert_eq!(requests(), 1, "both pages use the same answer");
    assert!(!first.contains("class=\"loading\""));

    tokio::time::sleep(Duration::from_millis(1100)).await;
    let later = setup.page(ALICE, &cookie).await;
    assert_eq!(updated(&first), updated(&later), "not the time of the data");

    let other = setup.login(&token(ADMIN_TOKEN)).await;
    setup.page(ALICE, &other).await;
    assert_eq!(requests(), 1, "logins must not share answers");

    // Reloading the page in the browser.
    let reload = client()
        .get(format!("{}{ALICE}", setup.base))
        .header(COOKIE, &cookie)
        .header(CACHE_CONTROL, "max-age=0");
    let html = reload.send().await.unwrap().text().await.unwrap();
    assert_eq!(requests(), 1);
    assert_ne!(updated(&first), updated(&html));

    let body = "return_to=%2Fusers%3Fpage%3D2".to_owned();
    let response = setup.post("/refresh", &cookie, body).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(response.headers()[LOCATION], "/users?page=2");
    setup.page(ALICE, &cookie).await;
    assert_eq!(requests(), 1);
    setup.page(ALICE, &other).await;
    assert_eq!(requests(), 0, "another login was refreshed");
}

#[tokio::test]
async fn different_parts_of_a_list_are_not_mixed_up() {
    let (setup, cookie) = with_user("Alice").await;
    let paths = [
        "/users".to_owned(),
        "/users?page=2".to_owned(),
        "/users?sort=-id".to_owned(),
        "/users?q=x".to_owned(),
        "/users?show=active".to_owned(),
        format!("{ALICE}/media"),
        format!("{ALICE}/media?page=2"),
        format!("{ALICE}/media?sort=-size"),
    ];
    let mut requests = HashSet::new();
    let mut titles = HashSet::new();
    for path in &paths {
        let html = setup.page(path, &cookie).await;
        assert!(titles.insert(title(&html).to_owned()), "{path}");
        requests.extend(setup.homeserver.take_requests());
    }
    assert_eq!(requests.len(), paths.len());
}

#[tokio::test]
async fn refreshing_needs_a_post_from_an_own_page() {
    let (setup, cookie) = with_user("Alice").await;
    let get = setup.get("/refresh", &cookie).await;
    assert_eq!(get.status(), StatusCode::METHOD_NOT_ALLOWED);
    let foreign = client()
        .post(format!("{}/refresh", setup.base))
        .header(ORIGIN, "https://evil.example")
        .header(COOKIE, &cookie);
    let foreign = foreign.send().await.unwrap();
    assert_eq!(foreign.status(), StatusCode::FORBIDDEN);
    let elsewhere = "return_to=%2F%2Fevil.example".to_owned();
    let response = setup.post("/refresh", &cookie, elsewhere).await;
    assert_eq!(response.headers()[LOCATION], "/");
    let empty = setup.post("/refresh", &cookie, String::new()).await;
    assert_eq!(empty.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn nothing_is_shown_without_a_session() {
    let (setup, _) = with_user("Alice").await;
    for path in UserTab::ALL.map(tab_path) {
        assert!(is_login_form(&setup.page(&path, "").await), "{path}");
    }
    for path in ["/users?page=0", "/users/x", "/rooms/x"] {
        assert!(is_login_form(&setup.page(path, "").await), "{path}");
    }
    assert!(setup.homeserver.take_requests().is_empty());
}

#[tokio::test]
async fn failures_are_explained_and_not_kept() {
    let setup = Setup::with(|config| config.homeserver.timeout = Duration::from_secs(1)).await;
    let cookie = setup.login_admin().await;
    for tab in UserTab::ALL {
        for (mode, expected) in [
            (Mode::Normal, "Not offered by this server"),
            (Mode::MissingFields, "Unexpected answer"),
            (Mode::NotJson, "Unexpected answer"),
            (Mode::Silent, "did not answer in time"),
        ] {
            // An answer without any connection is valid.
            if tab == UserTab::Connections && mode == Mode::MissingFields {
                continue;
            }
            setup.homeserver.set(|state| state.mode = mode);
            let html = setup.page(&tab_path(tab), &cookie).await;
            assert!(html.contains(expected), "{tab:?}: {html}");
            assert!(html.contains("class=\"tabs\"") && !html.contains("<b>"));
        }
    }
}

#[tokio::test]
async fn an_invalid_token_ends_the_session() {
    let (setup, cookie) = with_user("Alice").await;
    setup.homeserver.set(|state| state.tokens.clear());
    let html = setup.page(ALICE, &cookie).await;
    assert!(html.contains("Session ended"));
    assert!(html.contains(&format!("<a href=\"{ALICE}\">Log in</a>")));
    assert!(is_login_form(&setup.page(ALICE, &cookie).await));
}

#[tokio::test]
async fn the_tabs_can_be_used_while_waiting() {
    let (setup, cookie) = with_user("Alice").await;
    setup.homeserver.set(|state| state.mode = Mode::Silent);
    let mut response = setup.get(&format!("{ALICE}/devices"), &cookie).await;
    let start = tokio::time::timeout(Duration::from_secs(10), response.chunk());
    let start = start
        .await
        .expect("the page is held back")
        .unwrap()
        .unwrap();
    let start = String::from_utf8(start.to_vec()).unwrap();
    assert!(start.contains(&format!("href=\"{ALICE}/rooms\"")));
    assert!(start.contains("Loading devices of @alice:example.org, "));
}

#[tokio::test]
async fn the_own_user_and_links_to_other_sections_work() {
    let (setup, cookie) = with_user("Alice").await;
    let html = setup.page("/", &cookie).await;
    assert!(html.contains(&format!(
        "href=\"/users/%40admin%3Aexample.org\">{ADMIN}</a>"
    )));
    let file = setup.get("/media/x/a%2Fb%3Cb%3E", &cookie).await;
    assert_eq!(file.status(), StatusCode::OK);
    let html = file.text().await.unwrap();
    assert_eq!(title(&html), "x/a/b&#60;b&#62; - Media - tuwwelface");
}

#[tokio::test]
async fn clicking_a_header_sorts_a_table() {
    let (setup, cookie) = with_user("Text").await;
    let devices = json!({ "devices": [
        { "device_id": "B", "last_seen_ip": "192.0.2.10", "last_seen_ts": 0 },
        { "device_id": "c", "last_seen_ip": null, "last_seen_ts": 2000 },
        { "device_id": "A", "last_seen_ip": "192.0.2.9", "last_seen_ts": 1000 },
    ] });
    let path = "/_synapse/admin/v2/users/%40alice%3Aexample.org/devices";
    let answer = |state: &mut common::homeserver::State| {
        state.answers.insert(path.to_owned(), devices);
    };
    setup.homeserver.set(answer);
    for (label, up, down) in [
        ("Device ID", ["A", "B", "c"], ["c", "B", "A"]),
        ("Last IP address", ["A", "B", "c"], ["B", "A", "c"]),
        ("Last seen", ["A", "c", "B"], ["c", "A", "B"]),
    ] {
        let mut address = tab_path(UserTab::Devices);
        for (state, next, expected) in [
            (None, "Sort ascending", ["B", "c", "A"]),
            (Some("ascending"), "Sort descending", up),
            (Some("descending"), "Do not sort", down),
        ] {
            let html = setup.page(&address, &cookie).await;
            assert_eq!(first_cells(&html), expected, "{address}");
            assert_eq!(
                html.matches("aria-sort").count(),
                usize::from(state.is_some())
            );
            let link = header(&html, label);
            assert_eq!((link.1.as_str(), link.2.as_deref()), (next, state));
            address = link.0;
        }
        assert_eq!(address, tab_path(UserTab::Devices), "not back at the start");
    }
    let requests = setup.homeserver.take_requests();
    assert_eq!(requests.len(), 1, "sorting must not ask again");
}

#[tokio::test]
async fn every_table_can_be_sorted_by_every_column() {
    let (setup, cookie) = with_user(HOSTILE).await;
    let tabs = [
        UserTab::Identity,
        UserTab::Connections,
        UserTab::Devices,
        UserTab::Rooms,
        UserTab::Memberships,
        UserTab::Media,
        UserTab::Pushers,
    ];
    for path in ["/users".to_owned()].into_iter().chain(tabs.map(tab_path)) {
        let html = setup.page(&path, &cookie).await;
        let rows = first_cells(&html).len();
        let head = html.split("<thead>").nth(1).unwrap();
        let head = head.split("</thead>").next().unwrap();
        let columns = head.matches("<th ").count();
        assert_eq!(head.matches("?sort=").count(), columns, "{path}: {head}");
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
async fn the_complete_user_list_is_sorted() {
    let setup = Setup::new().await;
    // The order by time is the reverse of the one by ID.
    let users: Vec<_> = (0..230)
        .map(|n| json!({ "name": format!("@u{n:03}:x"), "last_seen_ts": 1000 - n }))
        .collect();
    let list = json!({ "users": users, "total": 230 });
    setup.homeserver.set(|state| {
        state.answers.insert(LIST.to_owned(), list);
    });
    let cookie = setup.login_admin().await;
    let html = setup.page("/users?q=u&sort=seen", &cookie).await;
    let cells = first_cells(&html);
    assert_eq!(
        (cells.len(), cells[0], cells[99]),
        (100, "@u229:x", "@u130:x")
    );
    assert!(html.contains("1 to 100 of 230"));
    assert!(html.contains("<input type=\"hidden\" name=\"sort\" value=\"seen\">"));
    assert_eq!(header(&html, "Last seen").0, "/users?q=u&sort=-seen");
    let html = setup.page("/users?q=u&sort=seen&page=3", &cookie).await;
    let cells = first_cells(&html);
    assert_eq!((cells.len(), cells[29]), (30, "@u000:x"));
    // A new order starts at the first page.
    assert_eq!(header(&html, "State").0, "/users?q=u&sort=state");
    let html = setup.page("/users?q=u&sort=-seen&page=9", &cookie).await;
    assert!(html.contains("nothing on page 9, 230 in total"));
    let query = "locked=true&from=0&limit=9007199254740991&dir=f&name=u";
    let requests = setup.homeserver.take_requests();
    assert_eq!(
        requests,
        [format!("GET {LIST}?{query}")],
        "one request for all"
    );
}

#[tokio::test]
async fn media_are_sorted_by_the_homeserver() {
    let (setup, cookie) = with_user("Text").await;
    let path = tab_path(UserTab::Media);
    for (sort, expected) in [
        ("", ""),
        ("id", "&order_by=media_id&dir=f"),
        ("name", "&order_by=upload_name&dir=f"),
        ("type", "&order_by=media_type&dir=f"),
        ("-size", "&order_by=media_length&dir=b"),
        ("-uploaded", "&order_by=created_ts&dir=b"),
    ] {
        let html = setup
            .page(&format!("{path}?sort={sort}&page=2"), &cookie)
            .await;
        let requests = setup.homeserver.take_requests();
        assert!(requests[0].ends_with(&format!("?from=100&limit=100{expected}")));
        assert!(sort.is_empty() || html.contains(&format!("?sort={sort}&#38;page=3")));
    }
}
