//! Changes to rooms.

use std::sync::Arc;

use axum::extract::Path;
use axum::extract::rejection::PathRejection;
use axum::response::Response;

use super::super::App;
use super::super::error::WebError;
use super::super::login;
use super::super::page::{PageContext, PageInfo};
use super::super::subject::Subject;
use super::{Done, Failure, Submitted, Texts, Values, ask, checked, perform, room_media};
use crate::auth::sessions::Login;
use crate::tuwunel::id::{RoomId, UserId};
use crate::tuwunel::room::Room;
use crate::view::actions::{Choice, Field, Form};
use crate::view::format::{moment, visible};
use crate::view::link;
use crate::view::rooms::RoomTab;

/// What can be done to a room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::web) enum Action {
    MakeAdmin,
    Join,
    Publish,
    Unpublish,
    Block,
    Unblock,
    Extremities,
    PurgeHistory,
    DeleteMedia,
    Delete,
}

impl Action {
    const ALL: [Self; 10] = [
        Self::MakeAdmin,
        Self::Join,
        Self::Publish,
        Self::Unpublish,
        Self::Block,
        Self::Unblock,
        Self::Extremities,
        Self::PurgeHistory,
        Self::DeleteMedia,
        Self::Delete,
    ];

    /// Name in addresses, label and description.
    fn texts(self) -> Texts {
        match self {
            Self::MakeAdmin => Texts::new(
                "make-admin",
                "Make room admin",
                "Give a user of this server the highest power level in the room.",
            ),
            Self::Join => Texts::new(
                "join",
                "Join a user",
                "Make a user of this server a member.",
            ),
            Self::Publish => Texts::new(
                "publish",
                "Publish in the directory",
                "List the room in the room directory.",
            ),
            Self::Unpublish => Texts::new(
                "unpublish",
                "Remove from the directory",
                "Take the room out of the room directory.",
            ),
            Self::Block => Texts::new("block", "Block", "Keep users of this server from joining."),
            Self::Unblock => {
                Texts::new("unblock", "Unblock", "Let users of this server join again.")
            }
            Self::Extremities => Texts::new(
                "reduce-extremities",
                "Reduce forward extremities",
                "Keep only the latest one.",
            ),
            Self::PurgeHistory => Texts::new(
                "purge-history",
                "Purge history",
                "Remove old events from this server.",
            ),
            Self::DeleteMedia => Texts::new(
                "delete-media",
                "Delete media",
                "Delete the files of this server that the room mentions.",
            ),
            Self::Delete => Texts::new(
                "delete",
                "Delete room",
                "Remove all local users, and the data of the room.",
            ),
        }
    }

    fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|action| action.texts().slug == slug)
    }

    fn applies(self, room: &Room) -> bool {
        let public = room.details.entry.public == Some(true);
        let blocked = room.block.as_ref().ok().map(|block| block.block);
        match self {
            Self::Publish => !public,
            Self::Unpublish => public,
            Self::Block => blocked != Some(true),
            Self::Unblock => blocked != Some(false),
            _ => true,
        }
    }

    /// Text that confirms the action, if it cannot be undone.
    fn typed(self, room: &RoomId) -> Option<String> {
        matches!(
            self,
            Self::Extremities | Self::PurgeHistory | Self::DeleteMedia | Self::Delete
        )
        .then(|| room.to_string())
    }
}

/// The actions offered for a room.
pub(in crate::web) fn choices(room: &Room) -> Vec<Choice> {
    let id = &room.details.entry.room_id;
    let applicable = Action::ALL
        .into_iter()
        .filter(|action| action.applies(room));
    applicable
        .map(|action| {
            let Texts {
                slug,
                label,
                description,
            } = action.texts();
            Choice {
                address: format!("{}/{slug}", RoomTab::Actions.address(id)),
                label,
                description,
            }
        })
        .collect()
}

struct Target {
    action: Action,
    room: RoomId,
}

impl Target {
    fn back(&self) -> (String, String) {
        (
            link::room(self.room.as_str()),
            format!("Room {}", self.room),
        )
    }

    fn address(&self) -> String {
        let slug = self.action.texts().slug;
        format!("{}/{slug}", RoomTab::Actions.address(self.room.as_str()))
    }
}

/// Checks the address of an action.
fn target(
    context: &PageContext,
    path: Result<Path<(String, String)>, PathRejection>,
) -> Result<(Target, PageInfo), Box<Response>> {
    let Some(login) = context.login() else {
        return Err(Box::new(login::required(context)));
    };
    let parsed = path
        .ok()
        .and_then(|Path((id, slug))| Some((id, Action::from_slug(&slug)?)));
    let Some((id, action)) = parsed else {
        return Err(Box::new(WebError::NotFound.into_page(context)));
    };
    let room = match Subject::new(&id, login) {
        Ok(room) => room,
        Err(error) => return Err(Box::new(error.into_page(context))),
    };
    match room.info(RoomTab::Actions, action.texts().label.to_owned()) {
        Ok(info) => {
            let target = Target {
                action,
                room: room.id,
            };
            Ok((target, info))
        }
        Err(error) => Err(Box::new(WebError::from(error).into_page(context))),
    }
}

/// Shows the form of an action.
pub(in crate::web) async fn form(
    context: PageContext,
    path: Result<Path<(String, String)>, PathRejection>,
) -> Response {
    let (target, info) = match target(&context, path) {
        Ok(found) => found,
        Err(response) => return *response,
    };
    let activity = format!("Loading overview of {}", target.room);
    let back = target.back();
    ask(context, &info, back, &activity, |app, login| async move {
        let room = app.client.room(login.token(), &target.room).await?.value;
        if !target.action.applies(&room) {
            let text = "The state of the room does not allow this.".to_owned();
            return Err(Failure::Refused(text));
        }
        let mut form = build(target.action, &room, &target.room, login.user_id());
        if target.action == Action::DeleteMedia {
            room_media::fill(&mut form, &app.client, &login, &target.room).await?;
        }
        form.address = target.address();
        Ok(vec![form])
    })
}

fn build(action: Action, room: &Room, id: &RoomId, own_id: &str) -> Form {
    let label = action.texts().label;
    let entry = &room.details.entry;
    let heading = match entry.label() {
        Some(name) => format!("{label}: {name} ({id})"),
        None => format!("{label}: {id}"),
    };
    let mut form = Form {
        heading,
        typed: action.typed(id),
        button: label,
        ..Form::default()
    };
    form.effects.push(format!(
        "The room has {} members, {} of them from this server.",
        entry.joined_members, entry.joined_local_members
    ));
    let mut effect = |text: &str| form.effects.push(text.to_owned());
    let user = || Field::text("user", "User ID", visible(own_id)).required();
    match action {
        Action::MakeAdmin => {
            effect(
                "The server acts as the member with the highest power level. That member has to be from this server.",
            );
            form.fields = vec![user()];
        }
        Action::Join => {
            effect(
                "If the room needs an invitation, you have to be in it with the right to invite.",
            );
            form.fields = vec![user()];
        }
        Action::Publish | Action::Unpublish => {
            effect(
                "This uses your own rights in the room: you have to be in it with enough power. Being a server administrator is not enough; \"Join a user\" and \"Make room admin\" give you that.",
            );
        }
        Action::Block => effect("Users of this server can no longer join. Members stay."),
        Action::Unblock => effect("Users of this server can join again."),
        Action::Extremities => {
            effect("All forward extremities but the latest one are removed.");
        }
        Action::PurgeHistory => {
            effect(
                "Events from before the chosen day are removed from this server. Other servers keep them.",
            );
            form.fields = vec![
                Field::date(
                    "before",
                    "Remove events from before (UTC), not in the future",
                )
                .required(),
                Field::check(
                    "delete_local_events",
                    "Also events of this server's users, which may then be lost for everyone",
                    false,
                ),
            ];
        }
        // Filled in with the files of the room, which need a request.
        Action::DeleteMedia => {}
        Action::Delete => {
            effect(
                "All users of this server leave the room, and its local aliases are removed. Other servers keep the room.",
            );
            form.fields = vec![
                Field::check(
                    "purge",
                    "Remove the data of the room from this server",
                    true,
                ),
                Field::check("block", "Keep users from joining again", false),
            ];
        }
    }
    form
}

/// What a submitted form asks for, checked.
enum Change {
    MakeAdmin(UserId),
    Join(UserId),
    Publish(bool),
    Block(bool),
    Extremities,
    PurgeHistory {
        before: u64,
        local: bool,
    },
    Delete {
        purge: bool,
        block: bool,
    },
    /// The mark of the files that the form showed.
    DeleteMedia(String),
}

impl Change {
    /// What the name of the action and the room do not say, for notices and
    /// the log.
    fn details(&self) -> String {
        match self {
            Self::MakeAdmin(user) | Self::Join(user) => format!(": {user}"),
            Self::PurgeHistory { before, local } => {
                let local = if *local { ", also local events" } else { "" };
                format!(": before {}{local}", moment(&Some(*before), ""))
            }
            Self::Delete { purge, block } => format!(": purge {purge}, block {block}"),
            Self::Publish(_) | Self::Block(_) | Self::Extremities | Self::DeleteMedia(_) => {
                String::new()
            }
        }
    }
}

fn check(action: Action, values: &Values, own_server: &str) -> Result<Change, String> {
    let user = || {
        UserId::parse(values.get("user").trim())
            .filter(|user| user.server() == own_server)
            .ok_or_else(|| format!("Enter the ID of a user of {own_server}."))
    };
    Ok(match action {
        Action::MakeAdmin => Change::MakeAdmin(user()?),
        Action::Join => Change::Join(user()?),
        Action::Publish | Action::Unpublish => Change::Publish(action == Action::Publish),
        Action::Block | Action::Unblock => Change::Block(action == Action::Block),
        Action::Extremities => Change::Extremities,
        Action::PurgeHistory => Change::PurgeHistory {
            before: values.deletion_date("before")?,
            local: values.is_checked("delete_local_events"),
        },
        Action::DeleteMedia => Change::DeleteMedia(values.get("files").to_owned()),
        Action::Delete => Change::Delete {
            purge: values.is_checked("purge"),
            block: values.is_checked("block"),
        },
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
    let room = &target.room;
    let checked = checked(&context, form, |values, login| {
        if let Some(expected) = target.action.typed(room) {
            values.confirmed(&expected)?;
        }
        check(target.action, values, login.server())
    });
    let (values, change) = match checked {
        Ok(checked) => checked,
        Err(response) => return *response,
    };
    let what = format!(
        "{} {}{}",
        target.action.texts().label,
        target.room,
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
        |app, login| async move { apply(app, login, target.room, change).await },
    )
}

async fn apply(
    app: Arc<App>,
    login: Arc<Login>,
    room: RoomId,
    change: Change,
) -> Result<Done, Failure> {
    let (client, token) = (&app.client, login.token());
    let mut done = Done::default();
    let task = |id: &str| (link::task(id), "Progress of the task".to_owned());
    match change {
        Change::MakeAdmin(user) => client.make_room_admin(token, &room, &user).await?,
        Change::Join(user) => client.join_room(token, &room, &user).await?,
        Change::Publish(publish) => {
            let result = client.set_published(token, &room, publish).await;
            result.map_err(|error| {
                if !error.has_code("M_FORBIDDEN") {
                    return error.into();
                }
                let actions = RoomTab::Actions.address(room.as_str());
                let ways = [("join", "Join a user"), ("make-admin", "Make room admin")];
                let links =
                    ways.map(|(slug, label)| (format!("{actions}/{slug}"), label.to_owned()));
                Failure::Forbidden(error, links.into())
            })?;
        }
        Change::Block(block) => client.set_room_block(token, &room, block).await?,
        Change::Extremities => {
            let removed = client.collapse_extremities(token, &room).await?;
            done.remark = format!("{removed} forward extremities were removed.");
        }
        Change::PurgeHistory { before, local } => {
            let id = client.purge_history(token, &room, before, local).await?;
            done.remark = "The server is purging in the background.".to_owned();
            done.links.push(task(&id));
        }
        Change::DeleteMedia(seen) => {
            return room_media::delete(client, &login, &room, &seen).await;
        }
        Change::Delete { purge, block } => {
            let id = client.delete_room(token, &room, purge, block).await?;
            done.remark = "The server is working on it in the background. The page of the task \
                           tells whether the room is really gone."
                .to_owned();
            done.links.push(task(&id));
        }
    }
    Ok(done)
}
