//! Other servers, and the pages of one of them.

use std::time::Duration;

use askama::Template;
use time::OffsetDateTime;

use super::room_names::RoomRow;
use super::table::{Column, Key, KeyOf, Rows};
use super::{filters, format, link};
use crate::tuwunel::federation::Destination;

/// Logical pages of a server, in the order of their menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerTab {
    /// Whether it can be reached.
    State,
    /// Rooms with users of both servers.
    Rooms,
}

impl ServerTab {
    /// All pages in menu order.
    pub const ALL: [Self; 2] = [Self::State, Self::Rooms];

    /// Name shown to the administrator.
    pub fn label(self) -> &'static str {
        match self {
            Self::State => "State",
            Self::Rooms => "Shared rooms",
        }
    }

    /// Address of this page for a server.
    pub fn address(self, server: &str) -> String {
        match self {
            Self::State => link::server(server),
            Self::Rooms => format!("{}/rooms", link::server(server)),
        }
    }
}

/// Columns of the list of servers.
pub(crate) const LIST: &[Column<KeyOf<Destination>>] = &[
    Column::text("server", "Server", |d| Key::text(&d.server)),
    Column::text("state", "State", |d| Key::text(state(d))),
    Column::text("since", "Failing since", |d| Key::time(d.failure_ts)),
    Column::text("latest", "Latest failure", |d| Key::time(d.retry_last_ts)),
    Column::number("pause", "Pause", |d| Key::time(d.retry_interval)),
];

/// Whether a failure of the server is recorded.
fn has_failed(server: &Destination) -> bool {
    [server.failure_ts, server.retry_last_ts]
        .into_iter()
        .flatten()
        .any(|time| time != 0)
}

/// Whether the pause after the latest failure is over. The homeserver keeps the
/// record long after that, so it says nothing about the present.
fn is_past_at(server: &Destination, now: u64) -> bool {
    has_failed(server) && next_attempt(server).is_some_and(|next| next < now)
}

fn now() -> u64 {
    let milliseconds = OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000;
    u64::try_from(milliseconds).unwrap_or_default()
}

fn is_past(server: &Destination) -> bool {
    is_past_at(server, now())
}

/// Whether requests to a server fail at present, as far as is known.
fn is_failing(server: &Destination) -> bool {
    has_failed(server) && !is_past(server)
}

fn state_at(server: &Destination, now: u64) -> &'static str {
    if !has_failed(server) {
        "no failures"
    } else if is_past_at(server, now) {
        "failed earlier"
    } else {
        "failing"
    }
}

fn state(server: &Destination) -> &'static str {
    state_at(server, now())
}

/// How long nothing is sent after the latest failure.
fn pause(server: &Destination) -> Option<String> {
    let pause = server.retry_interval.filter(|pause| *pause != 0)?;
    Some(format::seconds(Duration::from_millis(pause)))
}

/// When sending is tried again, in milliseconds since 1970.
fn next_attempt(server: &Destination) -> Option<u64> {
    let latest = server.retry_last_ts.filter(|time| *time != 0)?;
    Some(latest.saturating_add(server.retry_interval?))
}

/// All other servers.
#[derive(Template)]
#[template(path = "federation/list.html")]
pub(crate) struct List<'a> {
    pub list: Rows<'a, Destination>,
}

/// Path to a server and the menu of its pages.
#[derive(Template)]
#[template(path = "federation/intro.html")]
pub(crate) struct Intro<'a> {
    pub name: &'a str,
    pub current: ServerTab,
}

/// Shown for the homeserver itself, which has no such state.
#[derive(Template)]
#[template(path = "federation/own.html")]
pub(crate) struct Own<'a> {
    pub name: &'a str,
}

#[derive(Template)]
#[template(path = "federation/state.html")]
pub(crate) struct State<'a> {
    pub server: &'a Destination,
}

#[derive(Template)]
#[template(path = "federation/rooms.html")]
pub(crate) struct Rooms<'a> {
    pub list: Rows<'a, RoomRow>,
    pub names_problem: Option<&'a str>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(failure: Option<u64>, latest: Option<u64>, pause: Option<u64>) -> Destination {
        Destination {
            server: "x".to_owned(),
            failure_ts: failure,
            retry_last_ts: latest,
            retry_interval: pause,
        }
    }

    #[test]
    fn placeholders_are_not_failures() {
        for healthy in [server(None, Some(0), Some(0)), server(None, None, None)] {
            assert_eq!(state_at(&healthy, u64::MAX), "no failures");
            assert_eq!((pause(&healthy), next_attempt(&healthy)), (None, None));
        }
        let failing = server(Some(5_000), Some(10_000), Some(60_000));
        assert_eq!(state_at(&failing, 70_000), "failing");
        assert_eq!(state_at(&failing, 70_001), "failed earlier");
        assert_eq!(pause(&failing).as_deref(), Some("1 min 0 s"));
        assert_eq!(next_attempt(&failing), Some(70_000));
        // Without a time or a pause, it cannot be told that the failure is over.
        for unknown in [
            server(Some(5_000), None, Some(60_000)),
            server(Some(5_000), Some(10_000), None),
        ] {
            assert_eq!(state_at(&unknown, u64::MAX), "failing");
        }
        let extreme = server(None, Some(u64::MAX), Some(u64::MAX));
        assert_eq!(next_attempt(&extreme), Some(u64::MAX));
    }
}
