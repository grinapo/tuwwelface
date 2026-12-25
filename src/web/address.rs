//! What addresses of this service may contain.

use axum::http::Uri;
use serde::Deserialize;

/// Present in an address if something that is hidden at first is to be shown.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Reveal {
    Show,
}

/// Whether browsers will resolve `address` to a page of this service.
///
/// They treat "//host" and "/\host" as other hosts.
pub(super) fn is_local(address: &str) -> bool {
    address.starts_with('/')
        && !address.starts_with("//")
        && !address.contains('\\')
        && address.parse::<Uri>().is_ok()
}

/// The address, or the start page if it leads elsewhere.
pub(super) fn local_or_start(address: &str) -> &str {
    if is_local(address) { address } else { "/" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_local_addresses_are_accepted() {
        for good in ["/", "/users", "/users?page=2&q=%40a%3Ab"] {
            assert!(is_local(good), "{good:?} was refused");
        }
        for bad in [
            "",
            "users",
            "//evil.example",
            "/\\evil.example",
            "/\t/evil.example",
            "/a\r\nSet-Cookie: x=y",
            "https://evil.example/",
            "javascript:alert(1)",
        ] {
            assert!(!is_local(bad), "{bad:?} was accepted");
        }
    }
}
