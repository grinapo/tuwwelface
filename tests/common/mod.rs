//! Runs the real router on a local port.

#![allow(dead_code, reason = "each test program uses only some of this")]

pub mod forms;
pub mod homeserver;
pub mod html;
pub mod setup;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use axum::Router;
use reqwest::Client;
use reqwest::redirect::Policy;
use tokio::net::TcpListener;
use tuwwelface::config::Config;
use tuwwelface::web::App;

/// Address that the test configuration declares as its own.
pub const OWN_ORIGIN: &str = "https://admin.example.org";

/// The shipped asset directory.
pub fn shipped_assets() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/assets"))
}

/// Test configuration; `ui` is added to the `[ui]` section.
pub fn config(asset_dir: &Path, ui: &str) -> Config {
    let text = format!(
        r#"
        public_url = "{OWN_ORIGIN}"
        [homeserver]
        url = "http://127.0.0.1:1"
        public_url = "https://matrix.example.org"
        [ui]
        asset_dir = "{}"
        {ui}
        "#,
        asset_dir.display()
    );
    Config::parse(&text).expect("valid test configuration")
}

/// Starts a server and returns its address, without a trailing slash.
pub async fn start(router: impl FnOnce(Arc<App>) -> Router, config: Config) -> String {
    serve(router(App::new(config).expect("application state"))).await
}

/// Serves `router` on a free port and returns its address.
pub async fn serve(router: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("free port");
    let address = listener.local_addr().expect("local address");
    let service = router.into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, service).await });
    format!("http://{address}")
}

/// A client that shows redirects instead of following them.
pub fn client() -> Client {
    Client::builder()
        .redirect(Policy::none())
        .no_proxy()
        .build()
        .expect("client")
}
