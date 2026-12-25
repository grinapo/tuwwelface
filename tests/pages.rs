//! Drives the real router over HTTP: pages, headers, theme change, streaming.

mod common;

use std::time::Duration;

use axum::Router;
use axum::routing::get;
use common::{OWN_ORIGIN, client, config, shipped_assets, start};
use reqwest::header::{CONTENT_TYPE, COOKIE, LOCATION, ORIGIN, SET_COOKIE};
use reqwest::{Response, StatusCode};
use tokio::sync::oneshot;
use tuwwelface::web::error::Problem;
use tuwwelface::web::page::{PageContext, PageInfo, streamed};
use tuwwelface::web::{router, with_layers};

const FORM: &str = "application/x-www-form-urlencoded";

async fn app() -> String {
    start(router, config(shipped_assets(), "")).await
}

fn title(html: &str) -> &str {
    let start = html.find("<title>").expect("title") + "<title>".len();
    &html[start..start + html[start..].find("</title>").expect("title end")]
}

async fn post_theme(base: &str, origin: Option<&str>, body: &'static str) -> Response {
    let mut request = client()
        .post(format!("{base}/theme"))
        .header(CONTENT_TYPE, FORM)
        .body(body);
    if let Some(origin) = origin {
        request = request.header(ORIGIN, origin);
    }
    request.send().await.unwrap()
}

#[tokio::test]
async fn every_response_has_security_headers() {
    let ui = "font_hosts = [\"https://fonts.example\"]";
    let base = start(router, config(shipped_assets(), ui)).await;
    let http = client();
    let requests = [
        http.get(format!("{base}/")),
        http.get(format!("{base}/users")),
        http.get(format!("{base}/no/such/page")),
        http.get(format!("{base}/assets/x/layout.css")),
        http.get(format!("{base}/assets/x/missing.css")),
        http.get(format!("{base}/theme")),
        http.delete(format!("{base}/")),
        http.post(format!("{base}/theme")),
        http.post(format!("{base}/theme"))
            .header(ORIGIN, OWN_ORIGIN)
            .body("x".repeat(100_000)),
    ];
    for request in requests {
        let response = request.send().await.unwrap();
        let address = response.url().clone();
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .unwrap_or_else(|| panic!("{address} lacks {name}"))
                .to_str()
                .unwrap()
        };
        let policy = header("content-security-policy");
        assert!(policy.starts_with("default-src 'none'; script-src 'self'; style-src 'self';"));
        assert!(policy.contains("font-src 'self' https://fonts.example;"));
        assert!(policy.contains("form-action 'self';"));
        assert!(policy.contains("frame-ancestors 'none'; base-uri 'none'"));
        assert!(!policy.contains("unsafe"));
        assert_eq!(header("x-content-type-options"), "nosniff");
        assert_eq!(header("referrer-policy"), "same-origin");
        assert!(!header("cache-control").is_empty());
    }
}

#[tokio::test]
async fn errors_have_the_right_status() {
    let base = app().await;
    let http = client();
    let get = http.get(format!("{base}/nothing")).send().await.unwrap();
    assert_eq!(get.status(), StatusCode::NOT_FOUND);
    let wrong = http
        .post(format!("{base}/users"))
        .header(ORIGIN, OWN_ORIGIN)
        .send()
        .await
        .unwrap();
    assert_eq!(wrong.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert!(wrong.text().await.unwrap().contains("Method not allowed"));
}

#[tokio::test]
async fn hostile_addresses_are_escaped() {
    let base = app().await;
    let html = client()
        .get(format!("{base}/users?q=%22%3E%3Cscript%3E&r='x'&s=<b>"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(!html.contains("<script") && !html.contains("<b>"));
    assert!(html.contains("&#38;r="));
}

#[tokio::test]
async fn theme_change_sets_a_cookie_and_returns() {
    let base = app().await;
    let response = post_theme(
        &base,
        Some(OWN_ORIGIN),
        "theme=light&return_to=%2Fusers%3Fpage%3D2",
    )
    .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(response.headers()[LOCATION], "/users?page=2");
    let cookie = response.headers()[SET_COOKIE].to_str().unwrap();
    assert!(cookie.starts_with("theme=light; Path=/; "));
    assert!(cookie.contains("SameSite=Lax; HttpOnly; Secure"));

    let html = client()
        .get(format!("{base}/"))
        .header(COOKIE, "other=1; theme=light")
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(html.contains("/themes/light.css"));
    assert!(html.contains("name=\"theme\" value=\"dark\""));
}

#[tokio::test]
async fn unknown_theme_cookies_are_ignored() {
    let base = app().await;
    for cookie in ["theme=../../x", "theme=\"><script>", "theme", "theme="] {
        let response = client().get(format!("{base}/")).header(COOKIE, cookie);
        let html = response.send().await.unwrap().text().await.unwrap();
        assert!(html.contains("/themes/dark.css"), "{cookie:?}");
    }
}

#[tokio::test]
async fn invalid_theme_changes_are_refused() {
    let base = app().await;
    for body in [
        "theme=nothing&return_to=%2F",
        "theme=light&return_to=%2F%2Fevil.example",
        "theme=light&return_to=https%3A%2F%2Fevil.example",
        "theme=light&return_to=%2F%0D%0ASet-Cookie%3A%20a%3Db",
        "theme=light",
        "",
    ] {
        let response = post_theme(&base, Some(OWN_ORIGIN), body).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{body:?}");
        assert!(!response.headers().contains_key(SET_COOKIE));
    }
}

#[tokio::test]
async fn cross_site_posts_are_refused() {
    let base = app().await;
    for origin in [None, Some("null"), Some("https://evil.example")] {
        let response = post_theme(&base, origin, "theme=light&return_to=%2F").await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{origin:?}");
        assert!(!response.headers().contains_key(SET_COOKIE));
    }
}

#[tokio::test]
async fn oversized_bodies_are_refused() {
    let base = app().await;
    let response = client()
        .post(format!("{base}/theme"))
        .header(ORIGIN, OWN_ORIGIN)
        .header(CONTENT_TYPE, FORM)
        .body("x".repeat(100_000))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

/// Starts a server with one page whose content is whatever is sent to the
/// returned channel.
async fn streaming_page() -> (String, oneshot::Sender<Result<String, Problem>>) {
    let (sender, receiver) = oneshot::channel();
    let receiver = std::sync::Arc::new(std::sync::Mutex::new(Some(receiver)));
    let page = move |context: PageContext| async move {
        let receiver = receiver.lock().unwrap().take().expect("one request only");
        let info = PageInfo {
            title: vec!["<Slow>".to_owned()],
            section: None,
            intro: String::new(),
        };
        streamed(&context, &info, "Loading <things>", async move {
            receiver.await.expect("content")
        })
    };
    let routes = Router::new().route("/", get(page));
    let config = config(shipped_assets(), "");
    let base = start(|app| with_layers(routes, app), config).await;
    (base, sender)
}

async fn next_chunk(response: &mut Response) -> String {
    let chunk = tokio::time::timeout(Duration::from_secs(10), response.chunk());
    let chunk = chunk.await.expect("the page is held back").unwrap();
    String::from_utf8(chunk.expect("a part of the page").to_vec()).unwrap()
}

#[tokio::test]
async fn the_frame_arrives_before_the_content() {
    let (base, content) = streaming_page().await;
    let mut response = client().get(&base).send().await.unwrap();
    assert_eq!(response.headers()["x-accel-buffering"], "no");
    let start = next_chunk(&mut response).await;
    assert_eq!(title(&start), "&#60;Slow&#62; - tuwwelface");
    assert!(start.contains("class=\"bottom\""));
    assert!(start.contains("Loading &#60;things&#62;, "));
    assert!(!start.contains("</main>"));

    content.send(Ok("<h1>Done</h1>".to_owned())).unwrap();
    let rest = next_chunk(&mut response).await;
    assert!(rest.starts_with("<h1>Done</h1>") && rest.ends_with("</html>\n"));
}

#[tokio::test]
async fn late_errors_are_shown_in_the_page() {
    let (base, content) = streaming_page().await;
    let response = client().get(&base).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let problem = Problem {
        summary: "Failed".to_owned(),
        detail: "<script>alert(1)</script>".to_owned(),
        advice: "Try again.".to_owned(),
        link: None,
    };
    content.send(Err(problem)).unwrap();
    let html = response.text().await.unwrap();
    assert!(html.contains("role=\"alert\"") && html.contains("Try again."));
    assert!(!html.contains("<script"));
    assert!(html.ends_with("</html>\n"));
}

#[tokio::test]
async fn the_theme_button_works_on_every_router() {
    let (base, _content) = streaming_page().await;
    let response = post_theme(&base, Some(OWN_ORIGIN), "theme=light&return_to=%2F").await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
}
