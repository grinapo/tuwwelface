//! Templates and the data they show.
//!
//! Values are escaped by the template engine. The `safe` filter must not be
//! used on anything that comes from outside the program. The `visible` filter
//! must be used on everything that users of the homeserver can choose.

pub mod actions;
pub mod directory;
pub mod events;
pub mod federation;
mod filters;
pub mod format;
pub mod link;
pub mod media;
pub mod pager;
pub mod registration;
pub mod room_names;
pub mod rooms;
pub mod table;
pub mod tasks;
pub mod users;

use askama::Template;

/// Main sections, in the order of the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    /// Local user accounts.
    Users,
    /// Rooms known to the server.
    Rooms,
    /// Uploaded and cached files.
    Media,
    /// Published rooms.
    Directory,
    /// Abuse reports.
    Reports,
    /// Connections to other servers.
    Federation,
    /// Background tasks of the server.
    Tasks,
    /// Registration tokens.
    Tokens,
}

impl Section {
    /// All sections in menu order.
    pub const ALL: [Self; 8] = [
        Self::Users,
        Self::Rooms,
        Self::Media,
        Self::Directory,
        Self::Reports,
        Self::Federation,
        Self::Tasks,
        Self::Tokens,
    ];

    /// Name in addresses.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Users => "users",
            Self::Rooms => "rooms",
            Self::Media => "media",
            Self::Directory => "directory",
            Self::Reports => "reports",
            Self::Federation => "federation",
            Self::Tasks => "tasks",
            Self::Tokens => "tokens",
        }
    }

    /// Name shown to the user.
    pub fn label(self) -> &'static str {
        match self {
            Self::Users => "Users",
            Self::Rooms => "Rooms",
            Self::Media => "Media",
            Self::Directory => "Room directory",
            Self::Reports => "Abuse reports",
            Self::Federation => "Federation",
            Self::Tasks => "Scheduled tasks",
            Self::Tokens => "Registration tokens",
        }
    }

    /// The section with this name in addresses.
    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|section| section.slug() == slug)
    }
}

/// A choice in a form: name in addresses, label and whether it is chosen.
pub(crate) type Choice = (&'static str, &'static str, bool);

/// Everything from the start of a page up to its content.
#[derive(Template)]
#[template(path = "frame.html")]
pub(crate) struct Frame<'a> {
    pub title: &'a [String],
    pub section: Option<Section>,
    pub assets: &'a str,
    pub theme: &'a str,
    pub next_theme: &'a str,
    pub address: &'a str,
    pub updated: &'a str,
    pub user: Option<&'a str>,
    /// Number of results of changes.
    pub notices: usize,
    pub version: &'a str,
    pub source_url: &'a str,
    pub homeserver: &'a str,
    /// Offers the page for measurements.
    pub devtest: bool,
    pub status: StatusView,
}

/// The note on what is being waited for.
#[derive(Template)]
#[template(path = "loading.html")]
pub(crate) struct Loading<'a> {
    pub activity: &'a str,
}

/// Content of the status line.
#[derive(Default)]
pub(crate) struct StatusView {
    /// When the browser asks again, in htmx's trigger syntax.
    pub poll: Option<String>,
    /// Version and lag.
    pub server: Option<String>,
    /// Time at which the homeserver was asked.
    pub checked: Option<String>,
    pub problem: Option<String>,
    /// Everything that is running, with its duration.
    pub running: Vec<String>,
    /// The session has ended since the page was shown.
    pub ended: bool,
}

/// The status line alone, for replacing it in a page.
#[derive(Template)]
#[template(path = "status.html")]
pub(crate) struct StatusFragment {
    pub status: StatusView,
}

/// The login form.
#[derive(Template)]
#[template(path = "login.html")]
pub(crate) struct LoginForm<'a> {
    pub password: bool,
    /// Address and label of each way to single sign-on.
    pub sso: Vec<(String, String)>,
    pub user: &'a str,
    pub return_to: &'a str,
}

/// The page shown after logging out.
#[derive(Template)]
#[template(path = "logged_out.html")]
pub(crate) struct LoggedOut {
    /// The token was entered by the user and is still valid.
    pub kept_token: bool,
    /// Why the token could not be revoked.
    pub problem: Option<String>,
}

/// The start page.
#[derive(Template)]
#[template(path = "start.html")]
pub(crate) struct Start<'a> {
    pub user: &'a str,
    pub own_token: bool,
    pub homeserver: &'a str,
    pub version: &'a str,
}

/// An error inside a page.
#[derive(Template)]
#[template(path = "problem.html")]
pub(crate) struct ProblemView<'a> {
    pub summary: &'a str,
    pub detail: &'a str,
    pub advice: &'a str,
    pub link: Option<&'a (String, String)>,
    pub time: &'a str,
}

/// Tells where abuse reports go.
#[derive(Template)]
#[template(path = "reports.html")]
pub(crate) struct Reports<'a> {
    /// Main alias of the homeserver's admin room.
    pub admin_room: &'a str,
}

/// The page that starts measurements.
#[derive(Template)]
#[template(path = "devtest.html")]
pub(crate) struct DevTest<'a> {
    /// Where the results go.
    pub file: &'a str,
    pub running: bool,
}
