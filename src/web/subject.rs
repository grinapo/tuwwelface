//! The room that a page is about, and the parameters of its pages. The pages
//! of a room, its messages and its changes share these.

use std::num::NonZeroU32;

use askama::Template;
use serde::Deserialize;

use super::address::Reveal;
use super::error::WebError;
use super::page::PageInfo;
use crate::auth::sessions::Login;
use crate::tuwunel::event::Direction;
use crate::tuwunel::id::{RoomId, UserId};
use crate::tuwunel::room::Room;
use crate::view::Section;
use crate::view::rooms::{self as view, RoomTab};

/// Which members to list.
#[derive(Clone, Copy, Default, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Show {
    #[default]
    All,
    /// Only users of this homeserver.
    Local,
}

impl Show {
    /// Start of the title.
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::All => RoomTab::Members.label(),
            Self::Local => "Local members",
        }
    }

    /// Parameters in addresses, without the default.
    pub(super) fn parameters(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::All => &[],
            Self::Local => &[("show", "local")],
        }
    }

    pub(super) fn other(self) -> Self {
        match self {
            Self::All => Self::Local,
            Self::Local => Self::All,
        }
    }

    /// Whether to list the user with this ID.
    pub(super) fn includes(self, id: &str, own_server: &str) -> bool {
        match self {
            Self::All => true,
            Self::Local => UserId::parse(id).is_some_and(|id| id.server() == own_server),
        }
    }
}

/// Parameters of a room's pages. Not every page uses them.
#[derive(Clone, Default, Deserialize)]
pub(super) struct TabParameters {
    #[serde(default)]
    pub sort: String,
    pub page: Option<NonZeroU32>,
    #[serde(default)]
    pub show: Show,
    /// Position in the events or the hierarchy.
    pub from: Option<String>,
    #[serde(default)]
    pub dir: Direction,
    pub content: Option<Reveal>,
}

/// The room that a page is about.
pub(super) struct Subject {
    pub id: RoomId,
    /// Name, if its details were loaded recently.
    name: Option<String>,
}

impl Subject {
    /// Checks the ID in an address.
    pub(super) fn new(id: &str, login: &Login) -> Result<Self, WebError> {
        let Some(id) = RoomId::parse(id) else {
            let text = "This is not a room ID of the form !name:server or !name.";
            return Err(WebError::InvalidInput(text.to_owned()));
        };
        let details = login.cache().get::<Room>(&details_key(&id));
        let name = details.and_then(|room| room.value.details.entry.label().map(str::to_owned));
        Ok(Self { id, name })
    }

    /// Title, path and menu of a page. `title` is its most specific part.
    pub(super) fn info(&self, current: RoomTab, title: String) -> askama::Result<PageInfo> {
        let (id, name) = (self.id.as_str(), self.name.as_deref());
        Ok(PageInfo {
            title: vec![
                title,
                name.map_or_else(|| id.to_owned(), |name| format!("{name} ({id})")),
                Section::Rooms.label().to_owned(),
            ],
            section: Some(Section::Rooms),
            intro: view::Intro { id, name, current }.render()?,
        })
    }
}

/// Key of the details of a room in the cache.
pub(super) fn details_key(id: &RoomId) -> String {
    format!("room {id}")
}
