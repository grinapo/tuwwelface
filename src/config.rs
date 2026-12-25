//! Reads and validates the configuration file.
//!
//! Every value is checked while it is parsed, so the rest of the program can
//! rely on the types. This matters most for addresses, which are copied into
//! response headers and must not be able to add directives there.

use std::fmt;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use axum::http::Uri;
use serde::{Deserialize, Deserializer, de};

const HOUR: u64 = 60 * 60;
const DAY: u64 = 24 * HOUR;
/// Longest cookie lifetime that browsers accept.
const MAX_LIFETIME: Duration = Duration::from_secs(400 * DAY);

/// The whole configuration file.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Address and port to listen on.
    #[serde(default = "default_listen")]
    pub listen: SocketAddr,
    /// Address under which browsers reach this service.
    pub public_url: Origin,
    /// The homeserver being administered.
    pub homeserver: Homeserver,
    /// Login sessions.
    #[serde(default)]
    pub session: Session,
    /// Appearance and assets.
    #[serde(default)]
    pub ui: Ui,
}

/// The `[homeserver]` section.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Homeserver {
    /// Address used by this service.
    pub url: Origin,
    /// Address used by browsers, for single sign-on.
    pub public_url: Origin,
    /// Time limit of one request to the homeserver.
    #[serde(default = "default_timeout", deserialize_with = "timeout")]
    pub timeout: Duration,
}

/// The `[session]` section.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Session {
    /// Time from the last activity until a session expires.
    #[serde(deserialize_with = "lifetime")]
    pub lifetime: Duration,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            lifetime: Duration::from_secs(12 * HOUR),
        }
    }
}

/// The `[ui]` section.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Ui {
    /// Directory with style sheets, themes, fonts and icons.
    pub asset_dir: PathBuf,
    /// Theme for browsers that have not chosen one.
    pub theme: ThemeName,
    /// External hosts from which browsers may load font files.
    #[serde(deserialize_with = "font_hosts")]
    pub font_hosts: Vec<Origin>,
    /// Where users of this service can obtain its source code.
    pub source_url: WebUrl,
}

impl Default for Ui {
    fn default() -> Self {
        Self {
            asset_dir: PathBuf::from("/usr/share/tuwwelface/assets"),
            theme: ThemeName("dark".to_owned()),
            font_hosts: Vec::new(),
            source_url: WebUrl("https://hedge.grin.hu/s/MScsACYPjF".to_owned()),
        }
    }
}

impl Config {
    /// Reads and validates the file at `path`.
    pub fn load(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path)
            .with_context(|| format!("cannot read configuration file {}", path.display()))?;
        Self::parse(&text).with_context(|| format!("invalid configuration file {}", path.display()))
    }

    /// Parses and validates the text of a configuration file.
    pub fn parse(text: &str) -> Result<Self> {
        let config: Self = toml::from_str(text)?;
        ensure!(
            config.public_url.is_https() || config.public_url.is_loopback(),
            "public_url must use https, except on a loopback address: {}",
            config.public_url
        );
        Ok(config)
    }

    /// Settings that are valid, but leave something unprotected.
    pub fn warnings(&self) -> Vec<&'static str> {
        let mut warnings = Vec::new();
        let url = &self.homeserver.url;
        if !url.is_https() && !url.is_loopback() {
            warnings.push(
                "homeserver.url uses http to another host: passwords and access tokens cross \
                 the network in clear text",
            );
        }
        if !self.listen.ip().to_canonical().is_loopback() {
            warnings.push(
                "listen is not a loopback address: clients can bypass the reverse proxy, and \
                 without it their connection is not encrypted",
            );
        }
        warnings
    }
}

/// Scheme, host and optional port of a web server, in the form browsers send in
/// the `Origin` header.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Origin {
    https: bool,
    host: String,
    port: Option<u16>,
}

impl Origin {
    /// Whether the scheme is `https`.
    pub fn is_https(&self) -> bool {
        self.https
    }

    /// Whether the host always refers to the local machine.
    fn is_loopback(&self) -> bool {
        let bare = self.host.trim_matches(['[', ']']);
        self.host == "localhost"
            || self.host.ends_with(".localhost")
            || bare.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
    }
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let scheme = if self.https { "https" } else { "http" };
        write!(f, "{scheme}://{}", self.host)?;
        match self.port {
            Some(port) => write!(f, ":{port}"),
            None => Ok(()),
        }
    }
}

impl TryFrom<String> for Origin {
    type Error = anyhow::Error;

    fn try_from(text: String) -> Result<Self> {
        let uri = parse_web_uri(&text)?;
        ensure!(
            uri.path() == "/" && uri.query().is_none(),
            "address must not contain a path: {text:?}"
        );
        let https = uri.scheme_str() == Some("https");
        let authority = uri.authority().map_or("", |a| a.as_str());
        let host = uri.host().unwrap_or_default();
        let port = match authority.strip_prefix(host) {
            Some("") => None,
            Some(rest) => {
                let port = rest.strip_prefix(':').and_then(|p| p.parse::<u16>().ok());
                Some(port.with_context(|| format!("invalid port in address: {text:?}"))?)
            }
            None => bail!("invalid host in address: {text:?}"),
        };
        let default_port = if https { 443 } else { 80 };
        Ok(Self {
            https,
            host: host.to_ascii_lowercase(),
            port: port.filter(|&p| p != default_port),
        })
    }
}

/// A web address that is only shown as a link.
#[derive(Clone, Debug, Deserialize)]
#[serde(try_from = "String")]
pub struct WebUrl(String);

impl WebUrl {
    /// The address as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for WebUrl {
    type Error = anyhow::Error;

    fn try_from(text: String) -> Result<Self> {
        parse_web_uri(&text)?;
        Ok(Self(text))
    }
}

/// Parses an `http` or `https` address with a plain host and no credentials.
fn parse_web_uri(text: &str) -> Result<Uri> {
    let uri: Uri = text
        .parse()
        .with_context(|| format!("invalid address: {text:?}"))?;
    ensure!(
        matches!(uri.scheme_str(), Some("http" | "https")),
        "address must start with http:// or https://: {text:?}"
    );
    // `Uri` silently drops the fragment.
    ensure!(
        !text.contains('#'),
        "address must not contain '#': {text:?}"
    );
    let authority = uri.authority().map_or("", |a| a.as_str());
    ensure!(
        !authority.contains('@'),
        "address must not contain credentials"
    );
    ensure!(
        uri.host().is_some_and(is_plain_host),
        "invalid host in address: {text:?}"
    );
    Ok(uri)
}

fn is_plain_host(host: &str) -> bool {
    if let Some(inner) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        return inner.parse::<Ipv6Addr>().is_ok();
    }
    !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

/// Name of a theme, which is also the name of its file without the extension.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "String")]
pub struct ThemeName(String);

impl ThemeName {
    /// The name as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ThemeName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for ThemeName {
    type Error = anyhow::Error;

    fn try_from(text: String) -> Result<Self> {
        ensure!(
            (1..=32).contains(&text.len())
                && text
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
            "theme name must be 1 to 32 characters from a-z, 0-9 and '-': {text:?}"
        );
        Ok(Self(text))
    }
}

fn default_listen() -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, 8480))
}

fn default_timeout() -> Duration {
    Duration::from_secs(60)
}

/// Parses a whole number followed by `s`, `m`, `h` or `d`.
fn parse_duration(text: &str) -> Result<Duration> {
    let units = [('s', 1), ('m', 60), ('h', HOUR), ('d', DAY)];
    units
        .into_iter()
        .find_map(|(unit, seconds)| Some((text.strip_suffix(unit)?, seconds)))
        .filter(|(number, _)| number.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|(number, seconds)| number.parse::<u64>().ok()?.checked_mul(seconds))
        .map(Duration::from_secs)
        .with_context(|| {
            format!("invalid duration {text:?}, expected a form like \"60s\", \"12h\"")
        })
}

fn timeout<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Duration, D::Error> {
    let text = String::deserialize(deserializer)?;
    let value = parse_duration(&text).map_err(de::Error::custom)?;
    if value < Duration::from_secs(1) || value > Duration::from_secs(HOUR) {
        return Err(de::Error::custom("timeout must be between 1s and 1h"));
    }
    Ok(value)
}

fn lifetime<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Duration, D::Error> {
    let text = String::deserialize(deserializer)?;
    if text == "infinite" {
        return Ok(MAX_LIFETIME);
    }
    let value = parse_duration(&text).map_err(de::Error::custom)?;
    if value < Duration::from_secs(HOUR) || value > MAX_LIFETIME {
        return Err(de::Error::custom(
            "session lifetime must be between 1h and 400d, or \"infinite\"",
        ));
    }
    Ok(value)
}

fn font_hosts<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Origin>, D::Error> {
    let hosts = Vec::<Origin>::deserialize(deserializer)?;
    match hosts.iter().find(|host| !host.is_https()) {
        Some(host) => Err(de::Error::custom(format!(
            "font host must use https: {host}"
        ))),
        None => Ok(hosts),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str = r#"
        public_url = "https://admin.example.org"
        [homeserver]
        url = "http://127.0.0.1:8008"
        public_url = "https://matrix.example.org"
    "#;

    fn origin(text: &str) -> Result<Origin> {
        Origin::try_from(text.to_owned())
    }

    fn error_of(text: &str) -> String {
        format!("{:#}", Config::parse(text).expect_err("must be refused"))
    }

    #[test]
    fn minimal_file_gets_defaults() {
        let config = Config::parse(MINIMAL).unwrap();
        assert_eq!(config.listen.to_string(), "127.0.0.1:8480");
        assert_eq!(config.homeserver.timeout, Duration::from_secs(60));
        assert_eq!(config.session.lifetime, Duration::from_secs(12 * HOUR));
        assert_eq!(config.ui.theme.as_str(), "dark");
        assert!(config.ui.font_hosts.is_empty());
    }

    #[test]
    fn unprotected_settings_are_warned_about() {
        let warnings = |listen: &str, url: &str| {
            let text = MINIMAL.replace("http://127.0.0.1:8008", url);
            let config = Config::parse(&format!("listen = \"{listen}\"\n{text}")).unwrap();
            assert_eq!(config.homeserver.url.to_string(), url);
            config.warnings().len()
        };
        assert_eq!(warnings("127.0.0.1:1", "http://127.0.0.1:8008"), 0);
        assert_eq!(warnings("[::1]:1", "http://localhost:8008"), 0);
        assert_eq!(warnings("127.0.0.1:1", "https://matrix.example.org"), 0);
        assert_eq!(warnings("127.0.0.1:1", "http://matrix.example.org"), 1);
        assert_eq!(warnings("0.0.0.0:1", "http://matrix.example.org"), 2);
    }

    #[test]
    fn shipped_example_is_valid() {
        Config::parse(include_str!("../tuwwelface.example.toml")).unwrap();
    }

    #[test]
    fn unknown_and_missing_keys_are_refused() {
        assert!(error_of(&format!("{MINIMAL}\ntypo = 1")).contains("typo"));
        assert!(error_of(&format!("{MINIMAL}\n[sesion]")).contains("sesion"));
        assert!(error_of("public_url = \"https://a.example\"").contains("homeserver"));
        Config::parse("not toml").unwrap_err();
    }

    #[test]
    fn lifetime_range_is_enforced() {
        let with = |value: &str| {
            Config::parse(&format!("{MINIMAL}\n[session]\nlifetime = \"{value}\""))
                .map(|c| c.session.lifetime)
        };
        assert_eq!(with("1h").unwrap(), Duration::from_secs(HOUR));
        assert_eq!(with("400d").unwrap(), MAX_LIFETIME);
        assert_eq!(with("infinite").unwrap(), MAX_LIFETIME);
        for bad in [
            "59m",
            "401d",
            "",
            "h",
            "-1h",
            "+1h",
            "1.5h",
            "12",
            "12 h",
            "99999999999999999999d",
            "18446744073709551615d",
        ] {
            assert!(with(bad).is_err(), "{bad:?} was accepted");
        }
    }

    #[test]
    fn timeout_range_is_enforced() {
        let with = |value: &str| Config::parse(&format!("{MINIMAL}\ntimeout = \"{value}\""));
        with("1s").unwrap();
        with("1h").unwrap();
        with("0s").unwrap_err();
        with("61m").unwrap_err();
    }

    #[test]
    fn origins_are_normalised() {
        for (input, expected) in [
            ("https://Admin.Example.org/", "https://admin.example.org"),
            ("https://a.example:443", "https://a.example"),
            ("http://a.example:80", "http://a.example"),
            ("http://a.example:443", "http://a.example:443"),
            ("http://[::1]:8008", "http://[::1]:8008"),
        ] {
            assert_eq!(origin(input).unwrap().to_string(), expected);
        }
    }

    #[test]
    fn hostile_origins_are_refused() {
        for bad in [
            "",
            "a.example",
            "ftp://a.example",
            "javascript:alert(1)",
            "https://",
            "https://a.example/path",
            "https://a.example?q",
            "https://a.example#f",
            "https://user:secret@a.example",
            "https://a.example;script-src",
            "https://a.example,b.example",
            "https://*",
            "https://a.example 'unsafe-inline'",
            "https://a.example:99999",
            "https://a.example:",
            "https://[::1",
            "https://a.example\r\nX: y",
        ] {
            assert!(origin(bad).is_err(), "{bad:?} was accepted");
        }
    }

    #[test]
    fn credentials_are_not_repeated_in_errors() {
        let error = format!(
            "{:#}",
            origin("https://user:hunter2@a.example").unwrap_err()
        );
        assert!(!error.contains("hunter2"));
    }

    #[test]
    fn plain_http_is_limited_to_loopback() {
        let with = |url: &str| Config::parse(&MINIMAL.replace("https://admin.example.org", url));
        with("http://localhost:8480").unwrap();
        with("http://127.0.0.1:8480").unwrap();
        with("http://[::1]:8480").unwrap();
        with("http://admin.example.org").unwrap_err();
        with("http://localhost.example.org").unwrap_err();
    }

    #[test]
    fn font_hosts_must_use_https() {
        let with =
            |host: &str| Config::parse(&format!("{MINIMAL}\n[ui]\nfont_hosts = [\"{host}\"]"));
        assert_eq!(
            with("https://fonts.example").unwrap().ui.font_hosts.len(),
            1
        );
        with("http://fonts.example").unwrap_err();
    }

    #[test]
    fn theme_names_cannot_be_paths() {
        for bad in ["", "../dark", "a/b", "Dark", "a.b", "a b", &"a".repeat(33)] {
            assert!(ThemeName::try_from(bad.to_owned()).is_err(), "{bad:?}");
        }
    }
}
