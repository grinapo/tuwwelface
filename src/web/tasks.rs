//! Background tasks of the homeserver. They change by themselves, so they are
//! never taken from the cache.

use askama::Template;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use tracing::warn;

use super::error::WebError;
use super::list::MAX_SEARCH;
use super::login;
use super::page::{PageContext, PageInfo};
use super::whole_list::{ListParameters, SectionList, contains};
use super::{App, data};
use crate::auth::sessions::Login;
use crate::tuwunel::id::RoomId;
use crate::tuwunel::server::Task;
use crate::tuwunel::{Answer, ApiError};
use crate::view::Section;
use crate::view::tasks::{self as view, RoomLeft};

/// All tasks that the homeserver remembers.
pub(super) async fn list(
    context: PageContext,
    parameters: Result<Query<ListParameters>, QueryRejection>,
) -> Response {
    let list = SectionList {
        section: Section::Tasks,
        columns: view::LIST,
        activity: "Loading tasks",
        matches: |task: &Task, search| {
            let texts = [&*task.id, &*task.action, &*task.status].map(Some);
            contains(
                texts.into_iter().chain([task.resource_id.as_deref()]),
                search,
            )
        },
        is_cached: false,
    };
    list.show(
        context,
        parameters,
        |app, login| async move { app.client.tasks(login.token()).await },
        |list, login| {
            let server = login.server();
            view::List { list, server }.render()
        },
    )
}

/// A task with what could be found out about its effect.
struct Found {
    task: Option<Task>,
    room: Option<RoomLeft>,
}

/// Looks up a task. The homeserver has no request for a single task of any
/// kind, so it is taken from the list. After a room was deleted, the room is
/// looked up too.
async fn find(app: &App, login: &Login, id: &str) -> Result<Answer<Found>, ApiError> {
    let tasks = app.client.tasks(login.token()).await?;
    let task = tasks.value.into_iter().find(|task| task.id == id);
    let room = match task
        .as_ref()
        .filter(|task| view::is_finished_deletion(task))
    {
        Some(task) => match task.resource_id.as_deref().and_then(RoomId::parse) {
            Some(room) => Some(match app.client.room_exists(login.token(), &room).await {
                Ok(true) => RoomLeft::Known,
                Ok(false) => RoomLeft::Gone,
                Err(error) => RoomLeft::Unknown(error.to_string()),
            }),
            None => None,
        },
        None => None,
    };
    Ok(Answer {
        value: Found { task, room },
        size: tasks.size,
    })
}

fn progress<'a>(id: &'a str, found: &'a Found, server: &'a str) -> view::Progress<'a> {
    view::Progress {
        id,
        task: found.task.as_ref(),
        server,
        room: found.room.as_ref(),
    }
}

fn checked(id: &str) -> Result<(), WebError> {
    if id.len() > MAX_SEARCH {
        let text = format!("The task ID is longer than {MAX_SEARCH} bytes.");
        return Err(WebError::InvalidInput(text));
    }
    Ok(())
}

/// One task.
pub(super) async fn task(
    context: PageContext,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    if context.login().is_none() {
        return login::required(&context);
    }
    let Ok(Path(id)) = path else {
        return WebError::NotFound.into_page(&context);
    };
    if let Err(error) = checked(&id) {
        return error.into_page(&context);
    }
    let info = PageInfo {
        title: vec![id.clone(), Section::Tasks.label().to_owned()],
        section: Some(Section::Tasks),
        intro: String::new(),
    };
    let asked = id.clone();
    data::show_uncached(
        context,
        &info,
        &format!("Loading task {id}"),
        |app, login| async move {
            let found = find(&app, &login, &asked).await?;
            Ok(Answer {
                value: (found.value, login.server().to_owned()),
                size: found.size,
            })
        },
        move |(found, server): &(Found, String)| {
            view::Details {
                id: &id,
                progress: progress(&id, found, server),
            }
            .render()
        },
    )
}

/// The state of a task alone, for updating its page.
pub(super) async fn state(
    context: PageContext,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    let Some(login) = context.login().cloned() else {
        return Html("<section><p class=\"failure\">Session ended.</p></section>").into_response();
    };
    let Ok(Path(id)) = path else {
        return WebError::NotFound.into_page(&context);
    };
    if let Err(error) = checked(&id) {
        return error.into_page(&context);
    }
    let found = match find(context.app(), &login, &id).await {
        Ok(found) => found.value,
        Err(error) => {
            warn!(user_id = login.user_id(), %error, "loading a task failed");
            // An error status leaves the page as it is, and it asks again. A
            // token that became invalid is handled by the status line.
            return StatusCode::BAD_GATEWAY.into_response();
        }
    };
    match progress(&id, &found, login.server()).render() {
        Ok(html) => Html(html).into_response(),
        Err(error) => WebError::from(error).into_page(&context),
    }
}
