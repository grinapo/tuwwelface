//! Addresses of the pages about one thing.

use super::Section;
use crate::text::percent_encode as encode;
use crate::tuwunel::id::{EventId, RoomId, UserId};

/// A text reduced to characters without a meaning anywhere, for places such as
/// cookies and form values. Device IDs, which are chosen by clients, are sent
/// by forms like this, which keeps them out of the source of pages.
pub fn encoded(text: &str) -> String {
    encode(text)
}

/// The text of an [`encoded`] one. Nothing if it is none.
pub fn decoded(value: &str) -> Option<String> {
    let mut bytes = value.bytes();
    let mut result = Vec::with_capacity(value.len());
    while let Some(byte) = bytes.next() {
        if byte != b'%' {
            result.push(byte);
            continue;
        }
        let digit = |byte: u8| char::from(byte).to_digit(16);
        let (high, low) = (digit(bytes.next()?)?, digit(bytes.next()?)?);
        result.push(u8::try_from(high * 16 + low).ok()?);
    }
    String::from_utf8(result).ok()
}

/// Main page of a section.
pub fn section(section: Section) -> String {
    format!("/{}", section.slug())
}

/// Page of a user of this homeserver.
pub fn user(id: &str) -> String {
    format!("/users/{}", encode(id))
}

/// Page of a room.
pub fn room(id: &str) -> String {
    format!("/rooms/{}", encode(id))
}

/// Page of a user, or of the user's server if it is not `own_server`, since
/// only users of this homeserver have a page. Nothing if this is no user ID.
pub fn person(id: &str, own_server: &str) -> Option<String> {
    let parsed = UserId::parse(id)?;
    Some(if parsed.server() == own_server {
        user(id)
    } else {
        server(parsed.server())
    })
}

/// Page of whatever has this ID: a user or a room.
pub fn target(id: &str, own_server: &str) -> Option<String> {
    let room = RoomId::parse(id).map(|_| room(id));
    room.or_else(|| person(id, own_server))
}

/// Page of a background task.
pub fn task(id: &str) -> String {
    format!("/tasks/{}", encode(id))
}

/// Page of another server.
pub fn server(name: &str) -> String {
    format!("/federation/{}", encode(name))
}

/// Page of an event, if this is an event ID.
pub fn event(room_id: &str, id: &str) -> Option<String> {
    EventId::parse(id)?;
    Some(format!("{}/event/{}", room(room_id), encode(id)))
}

/// Page of an uploaded file.
pub fn media(server: &str, id: &str) -> String {
    format!("/media/{}/{}", encode(server), encode(id))
}

/// Page of the file at an address such as `mxc://server/id`, if it is one.
pub fn mxc(address: &str) -> Option<String> {
    let (server, id) = address.strip_prefix("mxc://")?.split_once('/')?;
    (!server.is_empty() && !id.is_empty()).then(|| media(server, id))
}

/// An address with the given query parameters.
pub fn with_query(path: &str, parameters: &[(&str, &str)]) -> String {
    let mut address = path.to_owned();
    for (number, (name, value)) in parameters.iter().enumerate() {
        let separator = if number == 0 { '?' } else { '&' };
        address += &format!("{separator}{name}={}", encode(value));
    }
    address
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoding_can_be_reversed() {
        for id in ["ABC", "a b/%+\"'<>\u{202E}\nä"] {
            let value = super::encoded(id);
            assert!(value.bytes().all(|b| b.is_ascii_graphic()), "{value}");
            assert_eq!(super::decoded(&value).as_deref(), Some(id));
        }
        for broken in ["%", "%4", "%zz", "%ff"] {
            assert_eq!(super::decoded(broken), None, "{broken}");
        }
    }

    #[test]
    fn hostile_ids_stay_in_their_place() {
        assert_eq!(user("@a/../b?c#d:x"), "/users/%40a%2F..%2Fb%3Fc%23d%3Ax");
        assert_eq!(room("!a:\"><b>"), "/rooms/%21a%3A%22%3E%3Cb%3E");
        let query = with_query("/users", &[("q", "a&b=c"), ("page", "2")]);
        assert_eq!(query, "/users?q=a%26b%3Dc&page=2");
        assert_eq!(with_query("/users", &[]), "/users");
    }

    #[test]
    fn only_own_users_have_a_page() {
        let link = |id| person(id, "example.org");
        assert_eq!(
            link("@a:example.org").as_deref(),
            Some("/users/%40a%3Aexample.org")
        );
        assert_eq!(
            link("@a:other.x:8448").as_deref(),
            Some("/federation/other.x%3A8448")
        );
        assert_eq!(
            link("@a:sub.example.org").as_deref(),
            Some("/federation/sub.example.org")
        );
        for bad in ["", "a", "@a", "!a:example.org", "@a:x/y"] {
            assert_eq!(link(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn targets_can_be_rooms_and_users() {
        let link = |id| target(id, "example.org");
        assert_eq!(link("!a/b:x").as_deref(), Some("/rooms/%21a%2Fb%3Ax"));
        assert_eq!(link("@a:example.org"), Some(user("@a:example.org")));
        assert_eq!(link("@a:other.x").as_deref(), Some("/federation/other.x"));
        for bad in ["", "!", "@a", "#a:example.org", "javascript:alert(1)"] {
            assert_eq!(link(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn only_event_ids_become_links() {
        assert_eq!(
            event("!r:x", "$a/b").as_deref(),
            Some("/rooms/%21r%3Ax/event/%24a%2Fb")
        );
        assert_eq!(event("!r:x", ""), None);
        assert_eq!(event("!r:x", "a"), None);
    }

    #[test]
    fn only_media_addresses_become_links() {
        let link = mxc("mxc://example.org/a/b");
        assert_eq!(link.as_deref(), Some("/media/example.org/a%2Fb"));
        for bad in [
            "",
            "mxc://",
            "mxc://x",
            "mxc:///x",
            "javascript:alert(1)",
            "https://x/y",
        ] {
            assert_eq!(mxc(bad), None, "{bad:?}");
        }
    }
}
