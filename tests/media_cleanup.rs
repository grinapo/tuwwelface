//! Deleting old files: the date, the count and the confirmation.

mod common;

use common::forms::{encoded, send};
use common::setup::Setup;
use serde_json::json;

const COUNT: &str = "/media/cleanup/count";
const V1: &str = "/_synapse/admin/v1";
const ALICE: &str = "%40alice%3Aexample.org";
/// 2026-01-31, in milliseconds.
const DAY: u64 = 1_769_817_600_000;

async fn setup() -> (Setup, String) {
    let setup = Setup::new().await;
    setup.homeserver.set(|state| {
        let user = json!({ "user_id": "@alice:example.org", "displayname": null,
            "media_count": 3, "media_length": 5000 });
        let file = |id: &str, length: u64, time: u64| {
            json!({ "media_id": id, "media_length": length, "created_ts": time })
        };
        state.answers.extend([
            (
                format!("{V1}/statistics/users/media"),
                json!({ "total": 1, "users": [user] }),
            ),
            (
                format!("{V1}/users/{ALICE}/media"),
                json!({ "total": 3, "media": [
                    file("large", 3000, DAY - 1),
                    file("small", 1000, DAY - 1),
                    file("new", 1000, DAY),
                ] }),
            ),
            (format!("POST {V1}/media/delete"), json!({ "total": 1 })),
        ]);
    });
    let cookie = setup.login_admin().await;
    (setup, cookie)
}

async fn counted(setup: &Setup, cookie: &str, larger_than: &str) -> String {
    let fields = [("before", "2026-01-31"), ("larger_than", larger_than)];
    let response = setup.post(COUNT, cookie, encoded(&fields)).await;
    response.text().await.unwrap()
}

#[tokio::test]
async fn files_are_counted_before_the_confirmation() {
    let (setup, cookie) = setup().await;
    let html = counted(&setup, &cookie, "0").await;
    assert!(html.contains("3 files with 4.9 KiB"), "{html}");
    let requests = setup.homeserver.take_requests();
    let until = format!("until_ts={}", DAY - 1);
    assert!(requests.iter().any(|r| r.contains(&until)), "{requests:?}");
    // With a size, the files themselves are looked at.
    let html = counted(&setup, &cookie, "2000").await;
    assert!(html.contains("1 files with 2.9 KiB"), "{html}");
    assert!(html.contains("name=\"confirm\""), "{html}");
    assert!(setup.homeserver.take_changes().is_empty());

    let fields = [
        ("before", "2026-01-31"),
        ("larger_than", "2000"),
        ("confirm", "example.org"),
    ];
    let html = send(&setup, &cookie, "/media/cleanup", &fields).await;
    assert!(html.contains("1 files were deleted."), "{html}");
    assert_eq!(setup.homeserver.take_changes().len(), 1);
}

#[tokio::test]
async fn days_in_the_future_are_refused_everywhere() {
    let (setup, cookie) = setup().await;
    let day = ("before", "9999-01-01");
    for (path, confirm) in [
        (COUNT, "example.org"),
        ("/media/cleanup", "example.org"),
        ("/media/purge-cache", "example.org"),
        ("/rooms/%21a%3Ax/actions/purge-history", "!a:x"),
    ] {
        let html = send(&setup, &cookie, path, &[day, ("confirm", confirm)]).await;
        assert!(html.contains("is in the future"), "{path}: {html}");
    }
    assert!(setup.homeserver.take_changes().is_empty());
}

#[tokio::test]
async fn a_failed_count_offers_no_deletion() {
    let (setup, cookie) = setup().await;
    setup.homeserver.set(|state| {
        state
            .answers
            .remove(&format!("{V1}/statistics/users/media"));
    });
    let html = counted(&setup, &cookie, "0").await;
    assert!(html.contains("role=\"alert\""), "{html}");
    assert!(!html.contains("name=\"confirm\""), "{html}");
}
