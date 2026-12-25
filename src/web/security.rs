//! Response headers and the check against cross-site requests.

use std::fmt::Write as _;
use std::sync::Arc;

use anyhow::{Context, Result};
use axum::extract::{Request, State};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_SECURITY_POLICY, HeaderName, HeaderValue, ORIGIN, REFERRER_POLICY,
    X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, Method};
use axum::middleware::Next;
use axum::response::Response;
use tracing::warn;

use super::App;
use super::error::WebError;
use super::page::PageContext;
use crate::config::Config;

const SEC_FETCH_SITE: HeaderName = HeaderName::from_static("sec-fetch-site");

/// Header values that depend on the configuration.
pub(super) struct SecurityHeaders {
    content_security_policy: HeaderValue,
}

impl SecurityHeaders {
    pub(super) fn new(config: &Config) -> Result<Self> {
        let mut fonts = String::new();
        for host in &config.ui.font_hosts {
            write!(fonts, " {host}")?;
        }
        let policy = format!(
            "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; \
             font-src 'self'{fonts}; connect-src 'self'; form-action 'self'; \
             frame-ancestors 'none'; base-uri 'none'"
        );
        Ok(Self {
            content_security_policy: HeaderValue::try_from(policy)
                .context("cannot build the content security policy")?,
        })
    }
}

/// Adds the security headers to every response.
pub(super) async fn add_headers(
    State(app): State<Arc<App>>,
    request: Request,
    next: Next,
) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    // Pictures from users have a stricter policy of their own.
    headers
        .entry(CONTENT_SECURITY_POLICY)
        .or_insert_with(|| app.headers.content_security_policy.clone());
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    // Not "no-referrer": with that, browsers send "Origin: null" with forms,
    // and the check below could not recognise the interface's own requests.
    headers
        .entry(REFERRER_POLICY)
        .or_insert(HeaderValue::from_static("same-origin"));
    headers
        .entry(CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("private, no-cache"));
    response
}

/// Refuses requests that could change something unless they come from this
/// service's own pages.
pub(super) async fn refuse_cross_site(
    State(app): State<Arc<App>>,
    context: PageContext,
    request: Request,
    next: Next,
) -> Response {
    let reads_only = matches!(*request.method(), Method::GET | Method::HEAD);
    if reads_only || is_same_origin(request.headers(), &app.config.public_url.to_string()) {
        return next.run(request).await;
    }
    warn!(
        method = %request.method(),
        path = request.uri().path(),
        origin = ?request.headers().get(ORIGIN),
        "request refused: not from this service's own pages"
    );
    WebError::CrossSite.into_page(&context)
}

/// Both headers are set by the browser and cannot be changed by a page. Each
/// one present must match, and at least one must be present.
fn is_same_origin(headers: &HeaderMap, own_origin: &str) -> bool {
    let origin = headers.get(ORIGIN).map(|v| v == own_origin);
    let site = headers.get(SEC_FETCH_SITE).map(|v| v == "same-origin");
    origin.or(site).is_some() && origin.unwrap_or(true) && site.unwrap_or(true)
}

/// Whether a request for a picture comes from this service's own pages, or was
/// entered by the user. Reading a picture can make the homeserver fetch it from
/// elsewhere, which other sites must not be able to cause.
pub(super) fn is_own_picture_request(headers: &HeaderMap) -> bool {
    let site = headers.get(SEC_FETCH_SITE);
    site.is_some_and(|site| site == "same-origin" || site == "none")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_only_for_own_pages() {
        let check = |site: Option<&'static str>| {
            let site = site.map(|site| (SEC_FETCH_SITE, HeaderValue::from_static(site)));
            is_own_picture_request(&site.into_iter().collect())
        };
        assert!(check(Some("same-origin")) && check(Some("none")));
        for bad in [None, Some("same-site"), Some("cross-site"), Some("")] {
            assert!(!check(bad), "{bad:?}");
        }
    }

    #[test]
    fn origin_check() {
        const OWN: &str = "https://admin.example.org";
        for (origin, site, expected) in [
            (Some(OWN), Some("same-origin"), true),
            (Some(OWN), None, true),
            (None, Some("same-origin"), true),
            (None, None, false),
            (Some("null"), Some("same-origin"), false),
            (Some("https://evil.example"), None, false),
            (Some("https://admin.example.org.evil.example"), None, false),
            (Some("http://admin.example.org"), None, false),
            (Some(OWN), Some("same-site"), false),
            (Some(OWN), Some("cross-site"), false),
            (None, Some("none"), false),
        ] {
            let mut headers = HeaderMap::new();
            if let Some(value) = origin {
                headers.insert(ORIGIN, HeaderValue::from_static(value));
            }
            if let Some(value) = site {
                headers.insert(SEC_FETCH_SITE, HeaderValue::from_static(value));
            }
            assert_eq!(
                is_same_origin(&headers, OWN),
                expected,
                "origin {origin:?}, site {site:?}"
            );
        }
    }
}
