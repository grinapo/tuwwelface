//! Pages of single files and thumbnails, against a fake homeserver.

mod common;

use common::client;
use common::homeserver::Mode;
use common::html::{HOSTILE, assert_harmless, title};
use common::setup::{Setup, is_login_form};
use reqwest::header::{
    CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, COOKIE, LOCATION, X_CONTENT_TYPE_OPTIONS,
};
use reqwest::{Response, StatusCode};
use serde_json::{Value, json};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";
const LOCAL: &str = "/media/example.org/file";
const REMOTE: &str = "/media/other.example/file";
const API: &str = "/_synapse/admin/v1/media";
const API_THUMBNAIL: &str = "/_matrix/client/v1/media/thumbnail";

fn details(kind: &str, text: &str, user: Option<&str>) -> Value {
    json!({ "media_info": {
        "media_origin": "x", "user_id": user, "media_id": "file", "media_type": kind,
        "media_length": 1536, "upload_name": text, "created_ts": 1_769_890_443_000_u64,
        "last_access_ts": null, "quarantined_by": null, "safe_from_quarantine": false,
    } })
}

async fn with_files(kind: &str, text: &str) -> (Setup, String) {
    let setup = Setup::new().await;
    setup.homeserver.set(|state| {
        let local = details(kind, text, Some("@alice:example.org"));
        state
            .answers
            .insert(format!("{API}/example.org/file"), local);
        let remote = details(kind, text, None);
        state
            .answers
            .insert(format!("{API}/other.example/file"), remote);
        for server in ["example.org", "other.example"] {
            let path = format!("{API_THUMBNAIL}/{server}/file");
            state.files.insert(path, PNG.to_vec());
        }
    });
    let cookie = setup.login_admin().await;
    (setup, cookie)
}

/// Requests a picture as a page of this service does.
async fn picture(setup: &Setup, path: &str, cookie: &str) -> Response {
    from_site(setup, path, cookie, Some("same-origin")).await
}

async fn from_site(setup: &Setup, path: &str, cookie: &str, site: Option<&str>) -> Response {
    let mut request = client()
        .get(format!("{}{path}", setup.base))
        .header(COOKIE, cookie);
    if let Some(site) = site {
        request = request.header("sec-fetch-site", site);
    }
    request.send().await.unwrap()
}

fn assert_no_preview(response: &Response, reason: &str) {
    assert_eq!(response.status(), StatusCode::SEE_OTHER, "{reason}");
    let target = response.headers()[LOCATION].to_str().unwrap();
    assert!(target.contains("no-preview"), "{reason}: {target}");
}

#[tokio::test]
async fn a_local_file_is_shown_with_a_preview() {
    let (setup, cookie) = with_files("image/png", "cat.png").await;
    let html = setup.page(LOCAL, &cookie).await;
    assert_eq!(title(&html), "example.org/file - Media - tuwwelface");
    for expected in [
        "mxc://example.org/file",
        "href=\"/users/%40alice%3Aexample.org\"",
        "<bdi>cat.png</bdi>",
        "image/png",
        "1.5 KiB",
        "2026-01-31 20:14:03 UTC",
        "src=\"/media/example.org/file/thumbnail?size=large\"",
    ] {
        assert!(html.contains(expected), "{expected}: {html}");
    }
    assert!(!html.contains("belongs to another server"));
}

#[tokio::test]
async fn other_servers_are_only_asked_on_request() {
    let (setup, cookie) = with_files("image/png", "cat.png").await;
    let html = setup.page(REMOTE, &cookie).await;
    assert!(!html.contains("<img class=\"preview\""), "{html}");
    assert!(html.contains("href=\"/media/other.example/file?preview=show\""));
    assert!(html.contains("other.example, which can notice it"));
    assert!(html.contains("belongs to another server") && html.contains("not known"));
    let html = setup.page(&format!("{REMOTE}?preview=show"), &cookie).await;
    let source = "src=\"/media/other.example/file/thumbnail?size=large\"";
    assert!(html.contains(source), "{html}");
}

#[tokio::test]
async fn files_without_a_preview_say_so() {
    for (kind, expected) in [
        ("", "Files from encrypted rooms"),
        ("application/octet-stream", "Files from encrypted rooms"),
        ("video/mp4", "only pictures have one"),
        ("image/svg+xml", "only pictures have one"),
    ] {
        let (setup, cookie) = with_files(kind, "x").await;
        for path in [LOCAL.to_owned(), format!("{REMOTE}?preview=show")] {
            let html = setup.page(&path, &cookie).await;
            assert!(html.contains(expected), "{kind}: {html}");
            assert!(!html.contains("<img class=") && !html.contains(">Show preview<"));
        }
    }
}

#[tokio::test]
async fn hostile_texts_are_shown_safely() {
    let (setup, cookie) = with_files(HOSTILE, HOSTILE).await;
    for path in [LOCAL, REMOTE] {
        let html = setup.page(path, &cookie).await;
        assert_harmless(path, &html);
    }
}

#[tokio::test]
async fn unknown_files_are_explained() {
    let (setup, cookie) = with_files("image/png", "x").await;
    let html = setup.page("/media/other.example/other", &cookie).await;
    assert!(html.contains("role=\"alert\""), "{html}");
    assert!(html.contains("only known here if this server has stored a copy"));
}

#[tokio::test]
async fn the_form_leads_to_a_file() {
    let (setup, cookie) = with_files("image/png", "x").await;
    for (address, expected) in [
        ("mxc%3A%2F%2Fother.example%2Ffile", REMOTE),
        ("+other.example%2Ffile+", REMOTE),
        ("file", LOCAL),
    ] {
        let path = format!("/media/find?address={address}");
        let response = setup.get(&path, &cookie).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{address}");
        assert_eq!(response.headers()[LOCATION], expected);
    }
    for query in [
        "",
        "?address=",
        "?address=https%3A%2F%2Fx%2Fy",
        "?address=%2F%2Fx",
    ] {
        let response = setup.get(&format!("/media/find{query}"), &cookie).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{query}");
    }
}

#[tokio::test]
async fn thumbnails_are_sent_as_harmless_pictures() {
    let (setup, cookie) = with_files("image/png", "x").await;
    for (size, expected) in [
        ("small", "width=96&height=96&method=crop&animated=false"),
        ("large", "width=640&height=480&method=scale&animated=false"),
    ] {
        let path = format!("{LOCAL}/thumbnail?size={size}");
        let response = picture(&setup, &path, &cookie).await;
        assert_eq!(response.status(), StatusCode::OK);
        for (name, expected) in [
            (CONTENT_TYPE, "image/png"),
            (CONTENT_SECURITY_POLICY, "default-src 'none'; sandbox"),
            (CACHE_CONTROL, "private, max-age=300"),
            (X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ] {
            let values: Vec<_> = response.headers().get_all(&name).iter().collect();
            assert_eq!(values, [expected], "{name}");
        }
        assert_eq!(response.bytes().await.unwrap(), PNG);
        let expected = format!("GET {API_THUMBNAIL}/example.org/file?{expected}");
        assert_eq!(setup.homeserver.take_requests(), [expected]);
    }
}

#[tokio::test]
async fn anything_but_a_picture_is_replaced() {
    let (setup, cookie) = with_files("image/png", "x").await;
    let mut huge = PNG.to_vec();
    huge.resize(4 * 1024 * 1024 + 1, 0);
    let path = format!("{LOCAL}/thumbnail?size=small");
    for (name, content) in [
        ("page", b"<!DOCTYPE html><script>alert(1)</script>".to_vec()),
        (
            "SVG",
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>".to_vec(),
        ),
        ("nothing", Vec::new()),
        ("huge", huge),
    ] {
        setup.homeserver.set(|state| {
            let path = format!("{API_THUMBNAIL}/example.org/file");
            state.files.insert(path, content);
        });
        assert_no_preview(&picture(&setup, &path, &cookie).await, name);
    }
    setup.homeserver.set(|state| state.files.clear());
    assert_no_preview(&picture(&setup, &path, &cookie).await, "missing");
    setup.homeserver.set(|state| state.mode = Mode::Redirect);
    assert_no_preview(&picture(&setup, &path, &cookie).await, "redirect");
}

#[tokio::test]
async fn other_sites_cannot_load_thumbnails() {
    let (setup, cookie) = with_files("image/png", "x").await;
    let path = format!("{REMOTE}/thumbnail?size=large");
    for site in [Some("cross-site"), Some("same-site"), Some(""), None] {
        let response = from_site(&setup, &path, &cookie, site).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{site:?}");
    }
    assert!(setup.homeserver.take_requests().is_empty());
    let response = from_site(&setup, &path, &cookie, Some("none")).await;
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn invalid_addresses_are_refused_without_asking_the_homeserver() {
    let (setup, cookie) = with_files("image/png", "x").await;
    for (path, expected) in [
        ("/media/a%20b/file", StatusCode::BAD_REQUEST),
        ("/media/x/..", StatusCode::NOT_FOUND),
        ("/media/x/a%0Ab", StatusCode::BAD_REQUEST),
        (
            "/media/example.org/file?preview=yes",
            StatusCode::BAD_REQUEST,
        ),
        ("/media/%FF/file", StatusCode::NOT_FOUND),
        ("/media/example.org/file/thumbnail", StatusCode::BAD_REQUEST),
        (
            "/media/example.org/file/thumbnail?size=9",
            StatusCode::BAD_REQUEST,
        ),
        (
            "/media/a%20b/file/thumbnail?size=small",
            StatusCode::BAD_REQUEST,
        ),
        (
            "/media/%FF/file/thumbnail?size=small",
            StatusCode::NOT_FOUND,
        ),
    ] {
        let status = picture(&setup, path, &cookie).await.status();
        assert_eq!(status, expected, "{path}");
    }
    assert!(setup.homeserver.take_requests().is_empty());
}

#[tokio::test]
async fn nothing_is_shown_without_a_session() {
    let (setup, _) = with_files("image/png", "x").await;
    let thumbnail = format!("{LOCAL}/thumbnail?size=small");
    for path in [LOCAL, REMOTE, "/media/find?address=file", &thumbnail] {
        let html = picture(&setup, path, "").await.text().await.unwrap();
        assert!(is_login_form(&html), "{path}: {html}");
    }
    assert!(setup.homeserver.take_requests().is_empty());
}

#[tokio::test]
async fn lists_contain_thumbnails_of_local_pictures_only() {
    let (setup, cookie) = with_files("image/png", "x").await;
    setup.homeserver.set(|state| {
        let files = json!({ "total": 3, "media": [
            { "media_id": "picture", "media_type": "image/png" },
            { "media_id": "drawing", "media_type": "image/svg+xml" },
            { "media_id": "film", "media_type": "video/mp4" },
        ] });
        let path = "/_synapse/admin/v1/users/%40alice%3Aexample.org/media";
        state.answers.insert(path.to_owned(), files);
        let files = json!({
            "local": ["mxc://example.org/one"], "remote": ["mxc://other.example/two"],
        });
        let path = "/_synapse/admin/v1/room/%21a%3Ax/media";
        state.answers.insert(path.to_owned(), files);
    });
    for (path, shown) in [
        (
            "/users/%40alice%3Aexample.org/media",
            "/media/example.org/picture",
        ),
        ("/rooms/%21a%3Ax/media", "/media/example.org/one"),
    ] {
        let html = setup.page(path, &cookie).await;
        let expected = format!("src=\"{shown}/thumbnail?size=small\"");
        assert!(html.contains(&expected), "{html}");
        assert_eq!(html.matches("/thumbnail?").count(), 1, "{html}");
    }
}
