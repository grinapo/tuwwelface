//! Deleting the files of a room, against a fake homeserver.

mod common;

use common::forms::{encoded, send};
use common::setup::Setup;
use serde_json::{Value, json};

const ROOM: &str = "/rooms/%21a%3Ax";
const FORM: &str = "/rooms/%21a%3Ax/actions/delete-media";
const DETAILS: &str = "/_synapse/admin/v1/rooms/%21a%3Ax";
const MEDIA: &str = "/_synapse/admin/v1/room/%21a%3Ax/media";
const FILES: &str = "/_synapse/admin/v1/media/example.org";

fn media(local: &[&str]) -> Value {
    json!({ "local": local, "remote": ["mxc://other.example/r"] })
}

/// A room with these files of this server; `deletable` can be deleted.
async fn setup(local: &[&str], deletable: &[&str]) -> (Setup, String) {
    let setup = Setup::new().await;
    setup.homeserver.set(|state| {
        let answers = &mut state.answers;
        answers.insert(DETAILS.to_owned(), json!({ "room_id": "!a:x" }));
        answers.insert(format!("{DETAILS}/block"), json!({ "block": false }));
        answers.insert(MEDIA.to_owned(), media(local));
        for id in deletable {
            answers.insert(format!("DELETE {FILES}/{id}"), json!({}));
        }
    });
    let cookie = setup.login_admin().await;
    (setup, cookie)
}

/// The mark of the files that the form carries.
async fn mark(setup: &Setup, cookie: &str) -> String {
    let html = setup.page(FORM, cookie).await;
    let rest = html.split_once("name=\"files\" value=\"").expect(&html).1;
    rest.split_once('"').unwrap().0.to_owned()
}

fn deleted(setup: &Setup) -> Vec<String> {
    let changes = setup.homeserver.take_changes();
    changes.into_iter().map(|(change, _)| change).collect()
}

#[tokio::test]
async fn the_listed_files_of_this_server_are_deleted_once_each() {
    let local = [
        "mxc://example.org/b",
        "mxc://example.org/a",
        "mxc://example.org/b",
        "mxc://elsewhere.example/c",
        "mxc://example.org/..",
    ];
    let (setup, cookie) = setup(&local, &["a", "b"]).await;
    let html = setup.page(FORM, &cookie).await;
    for expected in [
        "The 2 files",
        "mxc://example.org/a</li>",
        "Files of other servers, 1 here",
        "2 addresses are not usable",
        "name=\"confirm\"",
    ] {
        assert!(html.contains(expected), "{expected}: {html}");
    }
    assert!(!html.contains("elsewhere.example"), "{html}");
    let mark = mark(&setup, &cookie).await;
    assert!(deleted(&setup).is_empty());

    let fields = [("confirm", "!a:x"), ("files", mark.as_str())];
    let html = send(&setup, &cookie, FORM, &fields).await;
    assert!(html.contains("2 files were deleted."), "{html}");
    let expected = ["a", "b"].map(|id| format!("DELETE {FILES}/{id}"));
    assert_eq!(deleted(&setup), expected);
}

#[tokio::test]
async fn nothing_is_deleted_without_confirmation_or_after_a_change_of_the_files() {
    let (setup, cookie) = setup(&["mxc://example.org/a"], &["a"]).await;
    let mark = mark(&setup, &cookie).await;
    let fields = [("confirm", "yes"), ("files", mark.as_str())];
    let html = send(&setup, &cookie, FORM, &fields).await;
    assert!(html.contains("has to be typed"), "{html}");

    setup.homeserver.set(|state| {
        let more = media(&["mxc://example.org/a", "mxc://example.org/new"]);
        state.answers.insert(MEDIA.to_owned(), more);
    });
    let fields = [("confirm", "!a:x"), ("files", mark.as_str())];
    let html = send(&setup, &cookie, FORM, &fields).await;
    assert!(html.contains("not done"), "{html}");
    assert!(deleted(&setup).is_empty());
}

#[tokio::test]
async fn files_that_are_gone_are_counted_and_other_errors_stop() {
    let local = ["mxc://example.org/a", "mxc://example.org/gone"];
    let (setup, cookie) = setup(&local, &["a"]).await;
    setup.homeserver.set(|state| {
        state.missing.insert(format!("DELETE {FILES}/gone"));
    });
    let seen = mark(&setup, &cookie).await;
    let fields = [("confirm", "!a:x"), ("files", seen.as_str())];
    let html = send(&setup, &cookie, FORM, &fields).await;
    assert!(
        html.contains("1 files were deleted. 1 were already gone."),
        "{html}"
    );

    setup.homeserver.set(|state| {
        state.forbidden.insert(format!("DELETE {FILES}/a"));
    });
    deleted(&setup);
    let html = send(&setup, &cookie, FORM, &fields).await;
    assert!(
        html.contains("stopped") && html.contains("1 after it were not tried"),
        "{html}"
    );
    assert_eq!(deleted(&setup), [format!("DELETE {FILES}/a")]);
}

#[tokio::test]
async fn a_room_without_known_files_offers_no_form() {
    let (setup, cookie) = setup(&[], &[]).await;
    let html = setup.page(FORM, &cookie).await;
    assert!(html.contains("No files of this server"), "{html}");
    assert!(!html.contains("name=\"files\""), "{html}");
    let menu = setup.page(&format!("{ROOM}/actions"), &cookie).await;
    assert!(menu.contains(FORM), "{menu}");
}

const CHOOSE: &str = "/media/selected/choose";
const SELECTED: &str = "/media/selected";

#[tokio::test]
async fn chosen_files_are_listed_and_deleted_after_typing_the_server() {
    let local = ["mxc://example.org/a", "mxc://example.org/b"];
    let (setup, cookie) = setup(&local, &["a", "b"]).await;
    let list = setup.page(&format!("{ROOM}/media"), &cookie).await;
    assert!(list.contains("action=\"/media/selected/choose\""), "{list}");
    // Only files of this server can be chosen.
    assert_eq!(list.matches("name=\"file\"").count(), 2, "{list}");

    let a = ("file", "mxc%3A%2F%2Fexample.org%2Fa");
    let response = setup.post(CHOOSE, &cookie, encoded(&[a, a])).await;
    let html = response.text().await.unwrap();
    assert!(html.contains("The 1 files"), "{html}");
    assert!(html.contains("mxc://example.org/a</li>"), "{html}");
    let html = send(&setup, &cookie, SELECTED, &[a, ("confirm", "yes")]).await;
    assert!(html.contains("has to be typed"), "{html}");
    assert!(deleted(&setup).is_empty());

    let html = send(&setup, &cookie, SELECTED, &[a, ("confirm", "example.org")]).await;
    assert!(html.contains("1 files were deleted."), "{html}");
    assert_eq!(deleted(&setup), [format!("DELETE {FILES}/a")]);
}

#[tokio::test]
async fn unusable_choices_are_refused() {
    let (setup, cookie) = setup(&[], &[]).await;
    for fields in [
        &[][..],
        &[("file", "mxc%3A%2F%2Fother.example%2Fa")],
        &[("file", "mxc%3A%2F%2Fexample.org%2F..")],
        &[("file", "%zz")],
        &[("file", "https%3A%2F%2Fexample.org%2Fa")],
    ] {
        let mut fields = fields.to_vec();
        fields.push(("confirm", "example.org"));
        for path in [CHOOSE, SELECTED] {
            let response = setup.post(path, &cookie, encoded(&fields)).await;
            assert_eq!(response.status(), 400, "{path} {fields:?}");
        }
    }
    assert!(deleted(&setup).is_empty());
}
