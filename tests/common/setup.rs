//! The service with a fake homeserver behind it, as seen by a browser.

use std::path::Path;
use std::sync::Arc;

use reqwest::header::{CONTENT_TYPE, COOKIE, ORIGIN, SET_COOKIE};
use reqwest::{Response, StatusCode};
use tuwwelface::config::Config;
use tuwwelface::measure::Measurements;
use tuwwelface::web::{App, router};

use super::homeserver::{Homeserver, PASSWORD};
use super::{OWN_ORIGIN, client, config, serve, shipped_assets};

/// The service, connected to a fake homeserver.
pub struct Setup {
    pub homeserver: Homeserver,
    pub app: Arc<App>,
    pub base: String,
}

impl Setup {
    pub async fn new() -> Self {
        Self::with(|_| {}).await
    }

    pub async fn with(change: impl FnOnce(&mut Config)) -> Self {
        Self::build(change, None).await
    }

    /// The service as started for measurements, which are written to `file`.
    pub async fn measuring(file: &Path) -> Self {
        let measurements = Measurements::open(file).unwrap();
        Self::build(|_| {}, Some(measurements)).await
    }

    async fn build(change: impl FnOnce(&mut Config), measurements: Option<Measurements>) -> Self {
        let homeserver = Homeserver::start().await;
        let mut config = config(shipped_assets(), "");
        config.homeserver.url = homeserver.url.clone().try_into().unwrap();
        change(&mut config);
        let app = App::with_measurements(config, measurements).unwrap();
        let base = serve(router(app.clone())).await;
        Self {
            homeserver,
            app,
            base,
        }
    }

    pub async fn get(&self, path: &str, cookie: &str) -> Response {
        let request = client().get(format!("{}{path}", self.base));
        request.header(COOKIE, cookie).send().await.unwrap()
    }

    pub async fn page(&self, path: &str, cookie: &str) -> String {
        self.get(path, cookie).await.text().await.unwrap()
    }

    pub async fn post(&self, path: &str, cookie: &str, body: String) -> Response {
        client()
            .post(format!("{}{path}", self.base))
            .header(ORIGIN, OWN_ORIGIN)
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(COOKIE, cookie)
            .body(body)
            .send()
            .await
            .unwrap()
    }

    pub async fn login(&self, body: &str) -> String {
        let response = self.post("/login", "", body.to_owned()).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        session_cookie(&response)
    }

    pub async fn login_admin(&self) -> String {
        self.login(&password("admin", PASSWORD)).await
    }
}

pub fn password(user: &str, password: &str) -> String {
    format!("method=password&user={user}&password={password}&return_to=%2Frooms%3Fpage%3D2")
}

pub fn token(token: &str) -> String {
    format!("method=token&token={token}")
}

pub fn session_cookie(response: &Response) -> String {
    let cookie = response.headers()[SET_COOKIE].to_str().unwrap();
    cookie.split(';').next().unwrap().to_owned()
}

pub fn is_login_form(html: &str) -> bool {
    html.contains("name=\"token\" type=\"password\"")
}
