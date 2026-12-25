//! Matrix identifiers and their use in addresses.

use std::fmt;

pub(super) use crate::text::percent_encode as encode;

/// Longest identifier that the Matrix specification allows, in bytes.
const MAX_LENGTH: usize = 255;

/// A user ID such as `@alice:example.org`.
///
/// Only the general form is checked. Existing servers have users whose names
/// do not follow the current rules, and they must be reachable too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserId(String);

impl UserId {
    /// Checks the form of an ID.
    pub fn parse(text: &str) -> Option<Self> {
        let (_, server) = text.strip_prefix('@')?.split_once(':')?;
        let is_valid = text.len() <= MAX_LENGTH && is_server_name(server) && is_printable(text);
        is_valid.then(|| Self(text.to_owned()))
    }

    /// The complete ID.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Name of the server the user belongs to.
    pub fn server(&self) -> &str {
        self.0.split_once(':').map_or("", |(_, server)| server)
    }
}

impl fmt::Display for UserId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A room ID such as `!abc:example.org`. In newer room versions it has no
/// server name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomId(String);

/// An event ID such as `$abc`. In old room versions it ends with a server name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventId(String);

impl RoomId {
    /// Checks the form of an ID.
    pub fn parse(text: &str) -> Option<Self> {
        is_opaque(text, '!').then(|| Self(text.to_owned()))
    }

    /// The complete ID.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl EventId {
    /// Checks the form of an ID.
    pub fn parse(text: &str) -> Option<Self> {
        is_opaque(text, '$').then(|| Self(text.to_owned()))
    }

    /// The complete ID.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Name of a homeserver, such as `example.org` or `example.org:8448`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerName(String);

impl ServerName {
    /// Checks the form of a name.
    pub fn parse(text: &str) -> Option<Self> {
        let is_valid = text.len() <= MAX_LENGTH && is_server_name(text);
        is_valid.then(|| Self(text.to_owned()))
    }

    /// The complete name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ServerName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Names an uploaded file: the server it belongs to and its ID there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaId {
    /// The server.
    pub server: ServerName,
    id: String,
}

impl MediaId {
    /// Checks both parts.
    pub fn new(server: &str, id: &str) -> Option<Self> {
        // As a part of an address, "." and ".." would lead elsewhere, even when
        // they are encoded.
        let is_valid = !["", ".", ".."].contains(&id) && id.len() <= MAX_LENGTH && is_printable(id);
        let server = ServerName::parse(server)?;
        is_valid.then(|| Self {
            server,
            id: id.to_owned(),
        })
    }

    /// The ID without the server.
    pub fn id(&self) -> &str {
        &self.id
    }
}

impl fmt::Display for MediaId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "mxc://{}/{}", self.server, self.id)
    }
}

impl fmt::Display for RoomId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for EventId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn is_opaque(text: &str, sigil: char) -> bool {
    text.len() <= MAX_LENGTH
        && text
            .strip_prefix(sigil)
            .is_some_and(|rest| !rest.is_empty())
        && is_printable(text)
}

/// Names like ".." are refused, as they would lead elsewhere in an address.
fn is_server_name(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c))
        && text.contains(|c: char| c.is_ascii_alphanumeric())
}

fn is_printable(text: &str) -> bool {
    !text.chars().any(|c| c.is_control() || c.is_whitespace())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_ids_are_checked() {
        for (good, server) in [
            ("@alice:example.org", "example.org"),
            ("@a/b?c#d%2F..:example.org:8448", "example.org:8448"),
            ("@Old_Name:x", "x"),
            ("@v6:[2001:db8::1]", "[2001:db8::1]"),
        ] {
            let id = UserId::parse(good).unwrap_or_else(|| panic!("{good:?} was refused"));
            assert_eq!((id.as_str(), id.server()), (good, server));
        }
        let long = format!("@{}:example.org", "a".repeat(250));
        for bad in [
            "",
            "alice",
            "@alice",
            "@alice:",
            "!room:example.org",
            "@a\n:example.org",
            "@a b:example.org",
            "@a:example.org/../../x",
            "@a:example.org?x",
            "@a:..",
            &long,
        ] {
            assert!(UserId::parse(bad).is_none(), "{bad:?} was accepted");
        }
    }

    #[test]
    fn room_and_event_ids_are_checked() {
        for rest in [
            "abc:example.org",
            "31hneApxJ_1o-63DmFrpeqnkFfWppnzWso1JvH3ogLM",
            "a/b?c#d%2F..",
        ] {
            let (room, event) = (format!("!{rest}"), format!("${rest}"));
            assert_eq!(RoomId::parse(&room).unwrap().as_str(), room);
            assert_eq!(EventId::parse(&event).unwrap().as_str(), event);
            assert!(RoomId::parse(&event).is_none() && EventId::parse(&room).is_none());
        }
        for rest in ["", "a b", "a\n", "\u{85}", &"a".repeat(255)] {
            assert!(RoomId::parse(&format!("!{rest}")).is_none(), "{rest:?}");
            assert!(EventId::parse(&format!("${rest}")).is_none(), "{rest:?}");
        }
        assert!(RoomId::parse("").is_none() && RoomId::parse("abc").is_none());
    }

    #[test]
    fn server_names_are_checked() {
        for good in ["example.org", "x:8448", "[2001:db8::1]:8448", "192.0.2.1"] {
            assert_eq!(ServerName::parse(good).unwrap().as_str(), good);
        }
        let long = "a".repeat(256);
        for bad in [
            "", ".", "..", "a/b", "a b", "a?b", "a%2Fb", "é", "a\n", &long,
        ] {
            assert!(ServerName::parse(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn media_ids_are_checked() {
        let id = MediaId::new("example.org", "a/b?c").unwrap();
        assert_eq!(id.to_string(), "mxc://example.org/a/b?c");
        let long = "a".repeat(256);
        for bad in ["", ".", "..", "a b", "a\n", &long] {
            assert!(MediaId::new("example.org", bad).is_none(), "{bad:?}");
        }
        assert!(MediaId::new("..", "a").is_none());
    }
}
