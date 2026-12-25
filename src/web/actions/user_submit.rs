//! Checking the submitted form of a change to a user account, and carrying it
//! out.

use std::sync::Arc;

use axum::extract::Path;
use axum::extract::rejection::PathRejection;
use axum::response::Response;

use super::super::App;
use super::super::page::PageContext;
use super::users::{Action, DEFAULT_REDACTIONS, target};
use super::{Done, Failure, Submitted, Values, checked, perform};
use crate::auth::sessions::Login;
use crate::tuwunel::Secret;
use crate::tuwunel::id::{RoomId, UserId};
use crate::tuwunel::user_actions::AccountChange;
use crate::view::format::visible;
use crate::view::link;

/// Longest accepted text of a server notice, in bytes.
const MAX_NOTICE: usize = 8000;
/// Longest accepted name, address or reason, in bytes.
const MAX_TEXT: usize = 1000;
/// Most events to redact per room.
const MAX_REDACTIONS: u64 = 100_000;

/// What a submitted form asks for, checked.
enum Change {
    Account(AccountChange),
    Password(Secret, bool),
    Suspend(bool),
    Deactivate(bool),
    Devices(Vec<String>),
    Redact(Option<String>, u64, bool),
    Media(u64),
    Join(RoomId),
    CrossSigning,
    Notice(String),
}

impl Change {
    /// What the name of the action and the user do not say, for notices and the
    /// log. Passwords, e-mail addresses and messages are left out.
    fn details(&self) -> String {
        match self {
            Self::Account(change) => {
                let fields = [
                    ("display name", change.displayname.is_some()),
                    ("picture", change.avatar_url.is_some()),
                    ("e-mail addresses", change.emails.is_some()),
                ];
                let changed: Vec<_> = fields
                    .iter()
                    .filter_map(|(name, is)| is.then_some(*name))
                    .collect();
                if changed.is_empty() {
                    String::new()
                } else {
                    format!(": {}", changed.join(", "))
                }
            }
            Self::Devices(devices) => format!(": {}", visible(&devices.join(", "))),
            Self::Redact(_, limit, as_yourself) => {
                let by = if *as_yourself {
                    ", with own account"
                } else {
                    ""
                };
                format!(": at most {limit} events per room{by}")
            }
            Self::Media(count) => format!(": {count} files"),
            Self::Join(room) => format!(": {room}"),
            Self::Password(_, true) => ": and log out all devices".to_owned(),
            Self::Password(_, false)
            | Self::Suspend(_)
            | Self::Deactivate(_)
            | Self::CrossSigning
            | Self::Notice(_) => String::new(),
        }
    }
}

fn lines(text: &str) -> Vec<String> {
    let lines = text.lines().map(str::trim);
    lines
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

fn limited<'a>(values: &'a Values, name: &'a str, limit: usize) -> Result<&'a str, String> {
    let text = values.get(name);
    if text.len() > limit {
        return Err(format!("A field is longer than {limit} bytes."));
    }
    Ok(text)
}

/// The password of a form, which was typed twice.
fn new_password(values: &Values) -> Result<Option<Secret>, String> {
    if values.get("password") != values.get("repeated") {
        return Err("The two passwords differ.".to_owned());
    }
    let password = values.secret("password");
    Ok((!values.get("password").is_empty()).then_some(password))
}

fn check(action: Action, values: &Values) -> Result<Change, String> {
    let account = Change::Account;
    let flag = AccountChange::default;
    Ok(match action {
        Action::Edit => {
            let mut change = AccountChange::default();
            // Browsers drop or rewrite line breaks in fields, so they do not
            // count. Only what was changed has to be short enough.
            let joined = |text: &str| text.replace(['\r', '\n'], "");
            let changed = |name: &str, old: &str| -> Result<Option<String>, String> {
                if joined(values.get(name)) == joined(values.get(old)) {
                    return Ok(None);
                }
                Ok(Some(limited(values, name, MAX_TEXT)?.to_owned()))
            };
            change.displayname = changed("displayname", "old_displayname")?;
            change.avatar_url = changed("avatar_url", "old_avatar_url")?;
            if lines(values.get("emails")) != lines(values.get("old_emails")) {
                change.emails = Some(lines(limited(values, "emails", MAX_TEXT)?));
            }
            if change.is_empty() {
                return Err("No field was changed.".to_owned());
            }
            account(change)
        }
        Action::ResetPassword => {
            let password = new_password(values)?.ok_or("The password is empty.")?;
            Change::Password(password, values.is_checked("logout_devices"))
        }
        Action::GrantAdmin | Action::RevokeAdmin => account(AccountChange {
            admin: Some(action == Action::GrantAdmin),
            ..flag()
        }),
        Action::Lock | Action::Unlock => account(AccountChange {
            locked: Some(action == Action::Lock),
            ..flag()
        }),
        Action::Suspend | Action::Unsuspend => Change::Suspend(action == Action::Suspend),
        Action::Deactivate | Action::Erase => Change::Deactivate(action == Action::Erase),
        Action::Reactivate => account(AccountChange {
            deactivated: Some(false),
            password: new_password(values)?,
            ..flag()
        }),
        Action::DeleteDevices => {
            let devices: Vec<String> = values.all("device").filter_map(link::decoded).collect();
            if devices.is_empty() {
                return Err("No device was chosen.".to_owned());
            }
            Change::Devices(devices)
        }
        Action::Redact => {
            let reason = limited(values, "reason", MAX_TEXT)?.trim();
            let limit = values.number("limit")?.unwrap_or(DEFAULT_REDACTIONS);
            if limit == 0 || limit > MAX_REDACTIONS {
                return Err(format!("The number of events is 1 to {MAX_REDACTIONS}."));
            }
            let reason = (!reason.is_empty()).then(|| reason.to_owned());
            Change::Redact(reason, limit, values.is_checked("as_yourself"))
        }
        Action::DeleteMedia => {
            let count = values.number("count")?.filter(|count| *count > 0);
            Change::Media(count.ok_or("The number of files is missing.")?)
        }
        Action::Join => {
            let room = RoomId::parse(values.get("room").trim());
            Change::Join(room.ok_or("This is not a room ID of the form !name:server or !name.")?)
        }
        Action::CrossSigning => Change::CrossSigning,
        Action::Notice => {
            // Browsers send line breaks of text areas as CR LF.
            let text = limited(values, "text", MAX_NOTICE)?.replace("\r\n", "\n");
            let text = text.trim();
            if text.is_empty() {
                return Err("The message is empty.".to_owned());
            }
            Change::Notice(text.to_owned())
        }
    })
}

/// Carries out an action.
pub(in crate::web) async fn submit(
    context: PageContext,
    path: Result<Path<(String, String)>, PathRejection>,
    form: Submitted,
) -> Response {
    let (target, info) = match target(&context, path) {
        Ok(found) => found,
        Err(response) => return *response,
    };
    let user = &target.user;
    let checked = checked(&context, form, |values, _| {
        if let Some(expected) = target.action.typed(user) {
            values.confirmed(&expected)?;
        }
        check(target.action, values)
    });
    let (values, change) = match checked {
        Ok(checked) => checked,
        Err(response) => return *response,
    };
    let what = format!(
        "{} {}{}",
        target.action.texts().label,
        target.user,
        change.details()
    );
    let back = target.back();
    let ticket = values.get("ticket");
    perform(
        context,
        &info,
        what,
        back,
        ticket,
        |app, login| async move { apply(app, login, target.user, change).await },
    )
}

async fn apply(
    app: Arc<App>,
    login: Arc<Login>,
    user: UserId,
    change: Change,
) -> Result<Done, Failure> {
    let (client, token) = (&app.client, login.token());
    let mut done = Done::default();
    let task = |id: &str| (link::task(id), "Progress of the task".to_owned());
    match change {
        Change::Account(change) => client.put_account(token, &user, &change).await?,
        Change::Password(password, logout) => {
            client
                .reset_password(token, &user, &password, logout)
                .await?;
        }
        Change::Suspend(suspend) => client.suspend(token, &user, suspend).await?,
        Change::Deactivate(erase) => client.deactivate(token, &user, erase).await?,
        Change::Devices(devices) => client.delete_devices(token, &user, &devices).await?,
        Change::Redact(reason, limit, as_yourself) => {
            let id = client
                .redact_events(token, &user, reason.as_deref(), limit, as_yourself)
                .await?;
            done.remark = "The server is redacting in the background.".to_owned();
            done.links.push(task(&id));
        }
        Change::Media(count) => {
            let deleted = client.delete_user_media(token, &user, count).await?;
            done.remark = format!("{deleted} of {count} files were deleted.");
        }
        Change::Join(room) => {
            client.join_room(token, &room, &user).await?;
            done.links
                .push((link::room(room.as_str()), format!("Room {room}")));
        }
        Change::CrossSigning => client.allow_cross_signing_replacement(token, &user).await?,
        Change::Notice(text) => client.send_server_notice(token, &user, &text).await?,
    }
    Ok(done)
}
