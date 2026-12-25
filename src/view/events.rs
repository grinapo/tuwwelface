//! Messages, state and single events of a room.

use std::ops::Not;

use askama::Template;
use serde_json::Value;

use super::pager::Pager;
use super::table::{Column, Header, Key, KeyOf};
use super::{filters, format, link};
use crate::tuwunel::event::{Event, StoredEvent};

/// Columns of the state of a room.
pub(crate) const STATE: &[Column<KeyOf<Event>>] = &[
    Column::text("type", "Type", |e| Key::text(&e.kind)),
    Column::text("key", "Key", |e| Key::maybe_text(&e.state_key)),
    Column::text("sender", "Sender", |e| Key::text(&e.sender)),
    Column::text("time", "Time", |e| Key::time(e.origin_server_ts)),
    Column::text("content", "Content", |e| Key::text(&e.content.to_string())),
];

/// A piece of the text of a JSON value.
pub(crate) struct Part {
    pub text: String,
    /// Page of the event that the text names.
    pub link: Option<String>,
}

/// JSON with line breaks and indentation, in which every value that is an event
/// ID links to the page of that event, under the given room.
fn linked_json(room: &str, value: &Value) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut plain = String::new();
    // Line breaks in the values themselves are escaped, so each value ends on
    // the line on which it starts.
    for (number, line) in format!("{value:#}").lines().enumerate() {
        if number > 0 {
            plain.push('\n');
        }
        let Some((before, id, after)) = event_value(line) else {
            plain += &format::visible(line);
            continue;
        };
        let Some(address) = link::event(room, id) else {
            plain += &format::visible(line);
            continue;
        };
        plain += &format::visible(before);
        parts.push(Part {
            text: std::mem::take(&mut plain),
            link: None,
        });
        parts.push(Part {
            text: format::visible(id),
            link: Some(address),
        });
        plain += after;
    }
    parts.push(Part {
        text: plain,
        link: None,
    });
    parts
}

/// Splits a line of indented JSON whose value is a text that starts with "$":
/// what comes before the text, the text, and what follows it. Texts that need
/// escapes are not found, as their form in JSON is not the ID.
fn event_value(line: &str) -> Option<(&str, &str, &str)> {
    let end = line
        .strip_suffix(',')
        .unwrap_or(line)
        .strip_suffix('"')?
        .len();
    let start = line[..end].rfind('"')? + 1;
    let (before, id) = (&line[..start], &line[start..end]);
    // A value follows its name or the indentation.
    let opening = &before[..start - 1];
    let is_value = opening.ends_with("\": ") || opening.trim().is_empty();
    (is_value && id.starts_with('$') && !id.contains('\\')).then(|| (before, id, &line[end..]))
}

/// What an event says, in the form that is easiest to read.
pub(crate) enum Content<'a> {
    /// A message: its kind, text and file.
    Message {
        kind: Option<&'a str>,
        text: &'a str,
        file: Option<&'a str>,
    },
    /// Anything else.
    Other(&'a Value),
}

impl<'a> Content<'a> {
    fn of(event: &'a Event) -> Self {
        let field = |name| event.content.get(name).and_then(Value::as_str);
        match (event.kind.as_str(), field("body")) {
            ("m.room.message" | "m.sticker", Some(text)) => Self::Message {
                kind: field("msgtype"),
                text,
                file: field("url"),
            },
            _ => Self::Other(&event.content),
        }
    }
}

#[derive(Template)]
#[template(path = "rooms/state.html")]
pub(crate) struct State<'a> {
    pub room: &'a str,
    pub server: &'a str,
    pub headers: &'a [Header],
    pub events: Vec<&'a Event>,
    pub pager: Pager,
}

/// Links from one part of the messages to others.
pub(crate) struct Turns {
    pub newest: Option<String>,
    pub newer: Option<String>,
    pub older: Option<String>,
    pub oldest: Option<String>,
}

/// Events of a room, the latest first.
#[derive(Template)]
#[template(path = "rooms/messages.html")]
pub(crate) struct Messages<'a> {
    pub room: &'a str,
    pub server: &'a str,
    pub events: Vec<&'a Event>,
    pub turns: Turns,
    /// Whether what the events say is part of the page.
    pub shows_content: bool,
    /// Address of the same page with or without it.
    pub other_view: String,
}

/// A single event.
#[derive(Template)]
#[template(path = "rooms/event.html")]
pub(crate) struct EventView<'a> {
    /// Room in the address of the page.
    pub room: &'a str,
    pub id: &'a str,
    pub server: &'a str,
    pub stored: &'a StoredEvent,
    pub shows_content: bool,
    pub other_view: String,
}

impl EventView<'_> {
    /// The room of the event, if it is not the one in the address. In the
    /// newest room versions, the first event of a room does not name it.
    pub fn other_room(&self) -> Option<&str> {
        let room = self.stored.event.room_id.as_deref()?;
        (room == self.room).not().then_some(room)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn event_ids_in_json_become_links() {
        let value = json!({
            "$key": "text", "event_id": "$a/b", "prev": ["$c:x", "$d"],
            "body": "costs $5", "quoted": "\"$e", "spaced": "$f g", "empty": "$",
        });
        let parts = linked_json("!r:x", &value);
        let links: Vec<_> = parts.iter().filter(|part| part.link.is_some()).collect();
        let texts: Vec<_> = links.iter().map(|part| part.text.as_str()).collect();
        assert_eq!(texts, ["$a/b", "$c:x", "$d"]);
        assert_eq!(
            links[0].link.as_deref(),
            Some("/rooms/%21r%3Ax/event/%24a%2Fb")
        );
        let whole: String = parts.iter().map(|part| part.text.as_str()).collect();
        assert_eq!(whole, format::json(&value));
    }

    #[test]
    fn odd_messages_are_shown_as_data() {
        let is_message = |event: Value| {
            let event: Event = serde_json::from_value(event).unwrap();
            matches!(Content::of(&event), Content::Message { .. })
        };
        let kind = "m.room.message";
        assert!(is_message(
            json!({ "type": kind, "content": { "body": "x" } })
        ));
        for event in [
            json!({ "type": kind, "content": { "body": 1 } }),
            json!({ "type": kind, "content": {} }),
            json!({ "type": kind, "content": "x" }),
            json!({ "type": kind }),
            json!({ "type": "m.room.topic", "content": { "body": "x" } }),
        ] {
            assert!(!is_message(event.clone()), "{event}");
        }
    }
}
