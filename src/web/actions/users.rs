//! Changes to user accounts.

use axum::extract::Path;
use axum::extract::rejection::PathRejection;
use axum::response::Response;

use super::super::error::WebError;
use super::super::login;
use super::super::page::{PageContext, PageInfo};
use super::{Failure, Submitted, Texts, ask, invalid, values};
use crate::tuwunel::id::UserId;
use crate::tuwunel::user::{MediaQuery, UserDetails};
use crate::view::actions::{Choice, Field, Form};
use crate::view::format::visible;
use crate::view::link;
use crate::view::users::UserTab;
use crate::view::{Section, users as users_view};

/// Events per room that the homeserver redacts if no number is given.
pub(super) const DEFAULT_REDACTIONS: u64 = 1000;

/// What can be done to a user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::web) enum Action {
    Edit,
    ResetPassword,
    GrantAdmin,
    RevokeAdmin,
    Lock,
    Unlock,
    Suspend,
    Unsuspend,
    Deactivate,
    Erase,
    Reactivate,
    DeleteDevices,
    Redact,
    DeleteMedia,
    Join,
    CrossSigning,
    Notice,
}

impl Action {
    const ALL: [Self; 17] = [
        Self::Edit,
        Self::ResetPassword,
        Self::GrantAdmin,
        Self::RevokeAdmin,
        Self::Lock,
        Self::Unlock,
        Self::Suspend,
        Self::Unsuspend,
        Self::Join,
        Self::Notice,
        Self::CrossSigning,
        Self::Redact,
        Self::DeleteMedia,
        Self::DeleteDevices,
        Self::Deactivate,
        Self::Erase,
        Self::Reactivate,
    ];

    /// Name in addresses, label and description.
    pub(super) fn texts(self) -> Texts {
        match self {
            Self::Edit => Texts::new("edit", "Edit account", "Display name, picture and e-mail."),
            Self::ResetPassword => {
                Texts::new("reset-password", "Reset password", "Set a new password.")
            }
            Self::GrantAdmin => Texts::new(
                "grant-admin",
                "Make administrator",
                "Give control over the whole server.",
            ),
            Self::RevokeAdmin => Texts::new(
                "revoke-admin",
                "Revoke administrator",
                "Take away control over the server.",
            ),
            Self::Lock => Texts::new("lock", "Lock", "Keep the user from using the account."),
            Self::Unlock => Texts::new("unlock", "Unlock", "Let the user use the account again."),
            Self::Suspend => Texts::new("suspend", "Suspend", "Let the user read, but not send."),
            Self::Unsuspend => Texts::new("unsuspend", "Unsuspend", "Let the user send again."),
            Self::Deactivate => {
                Texts::new("deactivate", "Deactivate", "Close the account for good.")
            }
            Self::Erase => Texts::new("erase", "Erase", "Deactivate and remove the profile."),
            Self::Reactivate => {
                Texts::new("reactivate", "Reactivate", "Open a deactivated account.")
            }
            Self::DeleteDevices => Texts::new(
                "delete-devices",
                "Log out devices",
                "Choose them on the page of the devices.",
            ),
            Self::Redact => Texts::new("redact", "Redact events", "Remove what the user sent."),
            Self::DeleteMedia => {
                Texts::new("delete-media", "Delete media", "Delete uploaded files.")
            }
            Self::Join => Texts::new(
                "join",
                "Join to a room",
                "Make the user a member of a room.",
            ),
            Self::CrossSigning => Texts::new(
                "allow-cross-signing-reset",
                "Allow cross-signing reset",
                "For a user who lost the keys.",
            ),
            Self::Notice => Texts::new(
                "notice",
                "Send server notice",
                "Send a message in the name of the server.",
            ),
        }
    }

    fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|action| action.texts().slug == slug)
    }

    /// Changes that would lock administrators out of their own account.
    fn is_forbidden_on_oneself(self) -> bool {
        matches!(
            self,
            Self::RevokeAdmin | Self::Lock | Self::Suspend | Self::Deactivate | Self::Erase
        )
    }

    /// Whether to offer the action for an account in this state.
    fn applies(self, user: &UserDetails, is_self: bool) -> bool {
        let is = |flag: Option<bool>| flag == Some(true);
        let active = !is(user.deactivated);
        if is_self && self.is_forbidden_on_oneself() {
            return false;
        }
        match self {
            Self::Edit | Self::ResetPassword | Self::Join | Self::CrossSigning | Self::Notice => {
                active
            }
            Self::GrantAdmin => active && !is(user.admin),
            Self::RevokeAdmin => active && is(user.admin),
            Self::Lock => active && !is(user.locked),
            Self::Unlock => is(user.locked),
            Self::Suspend => active && !is(user.suspended),
            Self::Unsuspend => is(user.suspended),
            Self::Deactivate => active,
            Self::Erase => !is(user.erased),
            Self::Reactivate => !active,
            Self::DeleteDevices | Self::Redact | Self::DeleteMedia => true,
        }
    }

    /// Text that confirms the action, if it cannot be undone.
    pub(super) fn typed(self, user: &UserId) -> Option<String> {
        matches!(
            self,
            Self::Deactivate | Self::Erase | Self::DeleteDevices | Self::Redact | Self::DeleteMedia
        )
        .then(|| user.to_string())
    }
}

/// The actions offered for an account.
pub(in crate::web) fn choices(user: &UserDetails, id: &str, own_id: &str) -> Vec<Choice> {
    let applicable = Action::ALL
        .into_iter()
        .filter(|action| action.applies(user, id == own_id));
    applicable
        .map(|action| {
            let Texts {
                slug,
                label,
                description,
            } = action.texts();
            let address = match action {
                Action::DeleteDevices => UserTab::Devices.address(id),
                _ => format!("{}/{slug}", UserTab::Actions.address(id)),
            };
            Choice {
                address,
                label,
                description,
            }
        })
        .collect()
}

/// The parts of a request about an action.
pub(super) struct Target {
    pub(super) action: Action,
    pub(super) user: UserId,
}

impl Target {
    fn info(&self) -> askama::Result<PageInfo> {
        let id = self.user.as_str();
        let intro = users_view::Intro {
            id,
            name: None,
            current: UserTab::Actions,
        };
        Ok(PageInfo {
            title: vec![
                self.action.texts().label.to_owned(),
                id.to_owned(),
                Section::Users.label().to_owned(),
            ],
            section: Some(Section::Users),
            intro: askama::Template::render(&intro)?,
        })
    }

    pub(super) fn back(&self) -> (String, String) {
        (
            link::user(self.user.as_str()),
            format!("Account of {}", self.user),
        )
    }

    fn address(&self) -> String {
        let slug = self.action.texts().slug;
        format!("{}/{slug}", UserTab::Actions.address(self.user.as_str()))
    }
}

/// Checks the address of an action.
pub(super) fn target(
    context: &PageContext,
    path: Result<Path<(String, String)>, PathRejection>,
) -> Result<(Target, PageInfo), Box<Response>> {
    let Some(login) = context.login() else {
        return Err(Box::new(login::required(context)));
    };
    let parsed = path
        .ok()
        .and_then(|Path((id, slug))| Some((UserId::parse(&id)?, Action::from_slug(&slug)?)));
    let Some((user, action)) = parsed else {
        return Err(Box::new(WebError::NotFound.into_page(context)));
    };
    if user.as_str() == login.user_id() && action.is_forbidden_on_oneself() {
        let text = "You cannot do this to your own account.".to_owned();
        return Err(Box::new(invalid(context, text)));
    }
    if user.server() != login.server() {
        let text = "Only accounts of this server can be changed.".to_owned();
        return Err(Box::new(invalid(context, text)));
    }
    let target = Target { action, user };
    match target.info() {
        Ok(info) => Ok((target, info)),
        Err(error) => Err(Box::new(WebError::from(error).into_page(context))),
    }
}

/// Shows the form of an action.
pub(in crate::web) async fn form(
    context: PageContext,
    path: Result<Path<(String, String)>, PathRejection>,
) -> Response {
    show(context, path, Vec::new())
}

/// Shows the form for what was chosen on a list, which is only the devices to
/// log out. It is a POST, so that they are not part of the address, where they
/// would reach the logs of a proxy and could exceed its limit; nothing is
/// changed by it.
pub(in crate::web) async fn choose(
    context: PageContext,
    path: Result<Path<(String, String)>, PathRejection>,
    chosen: Submitted,
) -> Response {
    let fields = match values(chosen) {
        Ok(fields) => fields,
        Err(text) => return invalid(&context, text),
    };
    let devices = fields.all("device").filter_map(link::decoded).collect();
    show(context, path, devices)
}

fn show(
    context: PageContext,
    path: Result<Path<(String, String)>, PathRejection>,
    devices: Vec<String>,
) -> Response {
    let (target, info) = match target(&context, path) {
        Ok(found) => found,
        Err(response) => return *response,
    };
    let activity = format!("Loading account of {}", target.user);
    let back = target.back();
    ask(context, &info, back, &activity, |app, login| async move {
        let token = login.token();
        let user = &target.user;
        let details = app.client.user(token, user).await?.value;
        let is_self = user.as_str() == login.user_id();
        if !target.action.applies(&details, is_self) {
            let text = "The state of the account does not allow this.".to_owned();
            return Err(Failure::Refused(text));
        }
        let mut form = build(target.action, &details, user);
        if is_self && let Some(warning) = own_session_warning(target.action) {
            form.effects.push(warning.to_owned());
        }
        match target.action {
            Action::DeleteDevices => {
                let known = app.client.devices(token, user).await?.value;
                if devices.is_empty()
                    || devices
                        .iter()
                        .any(|id| !known.iter().any(|device| &device.device_id == id))
                {
                    let text = "Choose one or more devices on the page of the devices.";
                    return Err(Failure::Refused(text.to_owned()));
                }
                form.items = devices.clone();
                let hidden = devices
                    .iter()
                    .map(|id| Field::hidden("device", link::encoded(id)));
                form.fields.extend(hidden);
            }
            Action::DeleteMedia => {
                let query = MediaQuery {
                    sort: None,
                    from: 0,
                    limit: 1,
                };
                let count = app.client.user_media(token, user, query).await?.value.total;
                if count == 0 {
                    return Err(Failure::Refused("The user has no files.".to_owned()));
                }
                form.effects.push(format!(
                    "The user has {count} files. Exactly these are deleted, the oldest first; \
                     files uploaded after now stay."
                ));
                form.fields.push(Field::hidden("count", count.to_string()));
            }
            _ => {}
        }
        form.address = target.address();
        Ok(vec![form])
    })
}

/// What an administrator should know before doing this to their own account.
fn own_session_warning(action: Action) -> Option<&'static str> {
    match action {
        Action::ResetPassword => {
            Some("This is your own account. Logging out all devices may end this session here too.")
        }
        Action::DeleteDevices => Some(
            "This is your own account. If the device of this session is among them, you are \
             logged out here.",
        ),
        _ => None,
    }
}

/// The form of an action, without what needs further requests.
fn build(action: Action, details: &UserDetails, user: &UserId) -> Form {
    let label = action.texts().label;
    let mut form = Form {
        heading: format!("{label}: {user}"),
        typed: action.typed(user),
        button: label,
        ..Form::default()
    };
    let mut effect = |text: &str| form.effects.push(text.to_owned());
    match action {
        Action::Edit => {
            effect("Only the fields you change are sent. An empty field removes the value.");
            effect("E-mail addresses: one per line. All others of the account are removed.");
            effect(
                "An address that another account has is not refused: both then list it, \
                 and password reset goes to this account.",
            );
            let name = details.displayname.clone().unwrap_or_default();
            let avatar = details.avatar_url.clone().unwrap_or_default();
            let emails = emails(details).join("\n");
            // The fields hold the values as they are, so that saving does not
            // change them; what cannot be seen in them is told here.
            for (label, value) in [("display name", &name), ("picture address", &avatar)] {
                if visible(value) != *value {
                    form.effects.push(format!(
                        "The {label} has invisible characters: {}",
                        visible(value)
                    ));
                }
            }
            form.fields = vec![
                Field::hidden("old_displayname", name.clone()),
                Field::hidden("old_avatar_url", avatar.clone()),
                Field::hidden("old_emails", emails.clone()),
                Field::text("displayname", "Display name", name),
                Field::text("avatar_url", "Picture (mxc address)", avatar),
                Field::area("emails", "E-mail addresses", emails),
            ];
        }
        Action::ResetPassword => {
            effect("The old password stops working.");
            form.fields = vec![
                Field::password("password", "New password").required(),
                Field::password("repeated", "Repeat the password").required(),
                Field::check("logout_devices", "Log out all devices", true),
            ];
        }
        Action::GrantAdmin => {
            effect("The user can do everything on this server, including what you can.");
        }
        Action::RevokeAdmin => effect("The user loses control over the server."),
        Action::Lock => effect("The user can no longer use the account. Nothing is deleted."),
        Action::Unlock => effect("The user can use the account again."),
        Action::Suspend => effect("The user can read, but cannot send or change anything."),
        Action::Unsuspend => effect("The user can send again."),
        Action::Deactivate => {
            effect(
                "The account is closed: all devices are logged out and the user leaves all rooms.",
            );
            effect("The name cannot be registered again.");
        }
        Action::Erase => {
            effect("The account is deactivated and its profile is removed.");
            effect("Messages that were sent stay; use \"Redact events\" for them first.");
        }
        Action::Reactivate => {
            effect("The account can be used again. Rooms are not joined again.");
            effect("Without a password the user can only log in by single sign-on.");
            form.fields = vec![
                Field::password("password", "New password"),
                Field::password("repeated", "Repeat the password"),
            ];
        }
        Action::DeleteDevices => {
            effect("These devices are logged out. Their encryption keys are lost.");
        }
        Action::Redact => {
            effect(
                "Messages, encrypted events and joins of the user are redacted in all rooms the user is in or banned from.",
            );
            effect("This runs as a task of the server; some events may fail for lack of rights.");
            form.fields = vec![
                Field::text("reason", "Reason, shown to others", ""),
                Field::number(
                    "limit",
                    "Most events per room",
                    DEFAULT_REDACTIONS.to_string(),
                ),
                Field::check(
                    "as_yourself",
                    "Redact with your own account, for rooms where the user cannot",
                    false,
                ),
            ];
        }
        Action::DeleteMedia => effect("The files are removed from the server."),
        Action::Join => {
            effect(
                "The user joins the room. If it needs an invitation, you have to be in it with the right to invite.",
            );
            form.fields = vec![Field::text("room", "Room ID", "").required()];
        }
        Action::CrossSigning => {
            effect(
                "For a short time the user can replace the cross-signing keys without further proof.",
            );
        }
        Action::Notice => {
            effect("The user receives the message in a room of the server.");
            form.fields = vec![Field::area("text", "Message", "").required()];
        }
    }
    form
}

fn emails(details: &UserDetails) -> Vec<String> {
    let ids = details.threepids.iter();
    ids.filter(|id| id.medium == "email")
        .map(|id| id.address.clone())
        .collect()
}
