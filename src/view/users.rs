//! User list and the pages of one user.

use std::collections::BTreeMap;

use askama::Template;

use super::media::is_picture;
use super::pager::Pager;
use super::room_names::{ROOM_ID, ROOM_NAME, RoomRow, WithNames};
use super::table::{Column, Header, Key, KeyOf};
use super::{Choice, filters, format, link};
use crate::tuwunel::user::{
    AccountData, Connection, Device, MediaColumn, MediaEntry, Pusher, ThirdPartyId, UserDetails,
    UserEntry,
};

/// Logical pages of a user, in the order of their menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserTab {
    /// Names and states of the account.
    Account,
    /// E-mail addresses and telephone numbers.
    Identity,
    /// Latest connections.
    Connections,
    /// Logged in devices.
    Devices,
    /// Rooms the user is in.
    Rooms,
    /// All rooms the user has a relation to.
    Memberships,
    /// Uploaded files.
    Media,
    /// Targets for push notifications.
    Pushers,
    /// Settings stored by programs.
    AccountData,
    /// Changes that can be made.
    Actions,
}

impl UserTab {
    /// All pages in menu order.
    pub const ALL: [Self; 10] = [
        Self::Account,
        Self::Identity,
        Self::Connections,
        Self::Devices,
        Self::Rooms,
        Self::Memberships,
        Self::Media,
        Self::Pushers,
        Self::AccountData,
        Self::Actions,
    ];

    /// Name in addresses. The account page has none, as it is the main one.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Account => "",
            Self::Identity => "identity",
            Self::Connections => "connections",
            Self::Devices => "devices",
            Self::Rooms => "rooms",
            Self::Memberships => "memberships",
            Self::Media => "media",
            Self::Pushers => "pushers",
            Self::AccountData => "account-data",
            Self::Actions => "actions",
        }
    }

    /// Name shown to the administrator.
    pub fn label(self) -> &'static str {
        match self {
            Self::Account => "Account",
            Self::Identity => "Identity",
            Self::Connections => "Connections",
            Self::Devices => "Devices",
            Self::Rooms => "Rooms",
            Self::Memberships => "Memberships",
            Self::Media => "Media",
            Self::Pushers => "Pushers",
            Self::AccountData => "Account data",
            Self::Actions => "Actions",
        }
    }

    /// The page with this name in addresses.
    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|tab| !slug.is_empty() && tab.slug() == slug)
    }

    /// Address of this page for a user.
    pub fn address(self, user: &str) -> String {
        match self {
            Self::Account => link::user(user),
            _ => format!("{}/{}", link::user(user), self.slug()),
        }
    }
}

/// Columns of the user list. The homeserver can sort only by the one without a
/// key.
pub(crate) const LIST: &[Column<Option<KeyOf<UserEntry>>>] = &[
    Column::text("id", "User ID", None),
    Column::text(
        "name",
        "Display name",
        Some(|u| Key::maybe_text(&u.displayname)),
    ),
    Column::text("state", "State", Some(|u| Key::text(&states(u).join(" ")))),
    Column::text("seen", "Last seen", Some(|u| Key::time(u.last_seen_ts))),
];

/// Columns of a user's e-mail addresses and telephone numbers.
pub(crate) const IDENTITY: &[Column<KeyOf<ThirdPartyId>>] = &[
    Column::text("kind", "Kind", |id| Key::text(&id.medium)),
    Column::text("address", "Address", |id| Key::text(&id.address)),
    Column::text("confirmed", "Confirmed", |id| Key::time(id.validated_at)),
    Column::text("added", "Added", |id| Key::time(id.added_at)),
];

/// Columns of a user's connections.
pub(crate) const CONNECTIONS: &[Column<KeyOf<Connection>>] = &[
    Column::text("ip", "IP address", |c| Key::address(&c.ip)),
    Column::text("seen", "Last seen", |c| Key::time(c.last_seen)),
];

/// Columns of a user's devices.
pub(crate) const DEVICES: &[Column<KeyOf<Device>>] = &[
    Column::text("id", "Device ID", |d| Key::text(&d.device_id)),
    Column::text("name", "Name", |d| Key::maybe_text(&d.display_name)),
    Column::text("ip", "Last IP address", |d| Key::address(&d.last_seen_ip)),
    Column::text("seen", "Last seen", |d| Key::time(d.last_seen_ts)),
];

/// Columns of a user's files, all sorted by the homeserver.
pub(crate) const MEDIA: &[Column<MediaColumn>] = &[
    Column::text("id", "Media ID", MediaColumn::Id),
    Column::text("name", "File name", MediaColumn::Name),
    Column::text("type", "Type", MediaColumn::Type),
    Column::number("size", "Size", MediaColumn::Size),
    Column::text("uploaded", "Uploaded", MediaColumn::Uploaded),
];

/// Columns of a user's pushers.
pub(crate) const PUSHERS: &[Column<KeyOf<Pusher>>] = &[
    Column::text("program", "Program", |p| {
        Key::text(format!("{} {}", p.app_display_name, p.app_id).trim())
    }),
    Column::text("device", "Device", |p| Key::text(&p.device_display_name)),
    Column::text("kind", "Kind", |p| Key::text(&p.kind)),
    Column::text("language", "Language", |p| Key::maybe_text(&p.lang)),
    Column::text("key", "Push key", |p| Key::text(&p.pushkey)),
    Column::text("settings", "Settings", |p| {
        Key::maybe_text(&p.data.as_ref().map(ToString::to_string))
    }),
];

/// Columns of all rooms a user has a relation to.
pub(crate) const MEMBERSHIPS: &[Column<KeyOf<RoomRow>>] = &[
    ROOM_NAME,
    ROOM_ID,
    Column::text("membership", "Membership", |r| Key::text(&r.membership)),
];

/// States of a user that need attention, as shown in the list.
fn states(user: &UserEntry) -> Vec<&'static str> {
    [
        (user.admin, "administrator"),
        (user.locked, "locked"),
        (user.deactivated, "deactivated"),
        (user.erased, "erased"),
    ]
    .into_iter()
    .filter_map(|(is_set, name)| is_set.then_some(name))
    .collect()
}

/// Path to the user and the menu of the user's pages.
#[derive(Template)]
#[template(path = "users/intro.html")]
pub(crate) struct Intro<'a> {
    pub id: &'a str,
    pub name: Option<&'a str>,
    pub current: UserTab,
}

/// The user list with its search form.
#[derive(Template)]
#[template(path = "users/list.html")]
pub(crate) struct List<'a> {
    pub search: &'a str,
    pub show: &'a [Choice],
    /// The chosen order as in the address, to be kept by the form.
    pub sort: &'a str,
    pub headers: &'a [Header],
    pub users: Vec<&'a UserEntry>,
    pub pager: Pager,
}

#[derive(Template)]
#[template(path = "users/account.html")]
pub(crate) struct Account<'a> {
    pub user: &'a UserDetails,
}

#[derive(Template)]
#[template(path = "users/identity.html")]
pub(crate) struct Identity<'a> {
    pub headers: &'a [Header],
    pub ids: Vec<&'a ThirdPartyId>,
}

#[derive(Template)]
#[template(path = "users/connections.html")]
pub(crate) struct Connections<'a> {
    pub headers: &'a [Header],
    pub connections: Vec<&'a Connection>,
}

#[derive(Template)]
#[template(path = "users/devices.html")]
pub(crate) struct Devices<'a> {
    /// Address of the form that logs out the chosen devices.
    pub delete: &'a str,
    pub headers: &'a [Header],
    pub devices: Vec<&'a Device>,
}

/// All rooms of a user, grouped by membership, the specified ones first.
pub(crate) fn membership_rows(memberships: &WithNames<BTreeMap<String, String>>) -> Vec<RoomRow> {
    const KNOWN: [(&str, &str); 5] = [
        ("join", "Joined"),
        ("invite", "Invited"),
        ("knock", "Asked to join"),
        ("leave", "Left"),
        ("ban", "Banned"),
    ];
    let names = memberships.names();
    let mut rows: Vec<_> = memberships
        .value
        .iter()
        .map(|(id, state)| {
            let place = KNOWN.iter().position(|(name, _)| name == state);
            let label = place.map_or(state.as_str(), |place| KNOWN[place].1);
            let row = RoomRow::new(names.find(id), label);
            (place.unwrap_or(KNOWN.len()), row)
        })
        .collect();
    rows.sort_by(|(a, x), (b, y)| (a, &x.membership).cmp(&(b, &y.membership)));
    rows.into_iter().map(|(_, row)| row).collect()
}

#[derive(Template)]
#[template(path = "users/rooms.html")]
pub(crate) struct Rooms<'a> {
    pub headers: &'a [Header],
    pub rooms: Vec<&'a RoomRow>,
    /// Whether there is a column for the membership.
    pub shows_membership: bool,
    pub names_problem: Option<&'a str>,
}

impl Rooms<'_> {
    /// Memberships and the number of rooms with each.
    fn counts(&self) -> BTreeMap<&str, usize> {
        let mut counts = BTreeMap::new();
        for room in &self.rooms {
            *counts.entry(room.membership.as_str()).or_default() += 1;
        }
        counts
    }
}

#[derive(Template)]
#[template(path = "users/media.html")]
pub(crate) struct Media<'a> {
    pub server: &'a str,
    pub headers: &'a [Header],
    pub media: &'a [MediaEntry],
    pub pager: Pager,
}

#[derive(Template)]
#[template(path = "users/pushers.html")]
pub(crate) struct Pushers<'a> {
    pub headers: &'a [Header],
    pub pushers: Vec<&'a Pusher>,
}

#[derive(Template)]
#[template(path = "users/account_data.html")]
pub(crate) struct AccountDataView<'a> {
    pub data: &'a AccountData,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_have_unique_addresses() {
        for tab in UserTab::ALL {
            let expected = (tab != UserTab::Account).then_some(tab);
            assert_eq!(UserTab::from_slug(tab.slug()), expected);
        }
        assert_eq!(UserTab::from_slug("account"), None);
        assert_eq!(UserTab::Devices.address("@a:x"), "/users/%40a%3Ax/devices");
    }

    #[test]
    fn memberships_are_grouped_in_a_fixed_order() {
        let memberships = [("!1", "ban"), ("!2", "new"), ("!3", "join"), ("!4", "ban")]
            .map(|(room, state)| (room.to_owned(), state.to_owned()))
            .into();
        let memberships = WithNames::new(memberships, Err("no names".to_owned()));
        let rows = membership_rows(&memberships);
        let rows: Vec<_> = rows
            .iter()
            .map(|row| (row.membership.as_str(), row.id.as_str()))
            .collect();
        let expected = [
            ("Joined", "!3"),
            ("Banned", "!1"),
            ("Banned", "!4"),
            ("new", "!2"),
        ];
        assert_eq!(rows, expected);
    }
}
