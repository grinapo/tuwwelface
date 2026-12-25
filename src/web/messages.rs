//! Messages of a room and single events.
//!
//! The homeserver lets administrators read rooms they are not in. What people
//! wrote is therefore shown only on request, page by page, and each time this
//! is logged.

use askama::Template;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Path, Query};
use axum::response::Response;
use serde::Deserialize;
use tracing::info;

use super::address::Reveal;
use super::data;
use super::error::WebError;
use super::list::{PER_PAGE, invalid_parameters};
use super::login;
use super::page::{self, PageContext};
use super::subject::{Subject, TabParameters};
use crate::tuwunel::event::{Direction, MessageList, MessageQuery, StoredEvent};
use crate::tuwunel::id::EventId;
use crate::view::events::{EventView, Messages, Turns};
use crate::view::link;
use crate::view::rooms::RoomTab;

/// Parameters of the page of an event.
#[derive(Deserialize)]
pub(super) struct EventParameters {
    content: Option<Reveal>,
}

/// Address of a part of the messages.
fn address(path: &str, from: Option<&str>, direction: Direction, shows_content: bool) -> String {
    let mut parameters = Vec::new();
    if let Some(from) = from {
        parameters.push(("from", from));
    }
    if direction == Direction::Newer {
        parameters.push(("dir", "newer"));
    }
    if shows_content {
        parameters.push(("content", "show"));
    }
    link::with_query(path, &parameters)
}

/// Links to other parts. They never include the content: showing it is a
/// decision for one page.
fn turns(path: &str, query: &MessageQuery, list: &MessageList) -> Turns {
    let to = |from: Option<&str>, direction| address(path, from, direction, false);
    let from = query.from.as_deref();
    let end = list.end.as_deref();
    let is_full = list.events.len() as u64 >= query.limit;
    // A position lies between two events, so the same one leads both ways.
    let (newer, older) = match query.direction {
        Direction::Older => (from, end),
        Direction::Newer => (end.filter(|_| is_full), from),
    };
    let is_newest = from.is_none() && query.direction == Direction::Older;
    let is_oldest = from.is_none() && query.direction == Direction::Newer;
    Turns {
        newest: (!is_newest).then(|| to(None, Direction::Older)),
        newer: newer.map(|from| to(Some(from), Direction::Newer)),
        older: older.map(|from| to(Some(from), Direction::Older)),
        oldest: (!is_oldest).then(|| to(None, Direction::Newer)),
    }
}

/// A part of the messages of a room.
pub(super) fn show(context: PageContext, room: &Subject, parameters: &TabParameters) -> Response {
    let Some(login) = context.login().cloned() else {
        return login::required(&context);
    };
    let query = MessageQuery {
        from: parameters.from.clone(),
        direction: parameters.dir,
        limit: PER_PAGE.into(),
    };
    let shows_content = parameters.content.is_some();
    let mut title = RoomTab::Messages.label().to_owned();
    title += &match (query.direction, &query.from) {
        (Direction::Older, None) => String::new(),
        (Direction::Older, Some(from)) => format!(" before {from}"),
        (Direction::Newer, None) => ", oldest".to_owned(),
        (Direction::Newer, Some(from)) => format!(" after {from}"),
    };
    if shows_content {
        title += ", with content";
    }
    let info = match room.info(RoomTab::Messages, title) {
        Ok(info) => info,
        Err(error) => return WebError::from(error).into_page(&context),
    };
    let id = room.id.clone();
    let path = RoomTab::Messages.address(id.as_str());
    let (shown_room, shown_query) = (id.clone(), query.clone());
    let response = data::show(
        context,
        &info,
        format!("room messages {id} {query:?}"),
        &format!("Loading messages of {id}"),
        |app, login| async move { app.client.messages(login.token(), &id, &query).await },
        move |list: &MessageList| {
            let (room, query) = (shown_room, shown_query);
            let mut events: Vec<_> = list.events.iter().collect();
            if query.direction == Direction::Newer {
                events.reverse();
            }
            let from = query.from.as_deref();
            let html = Messages {
                room: room.as_str(),
                server: login.server(),
                turns: turns(&path, &query, list),
                shows_content,
                other_view: address(&path, from, query.direction, !shows_content),
                events,
            }
            .render()?;
            if shows_content {
                info!(
                    user_id = login.user_id(),
                    room_id = %room,
                    events = list.events.len(),
                    position = from.unwrap_or("none"),
                    "content of messages shown"
                );
            }
            Ok(html)
        },
    );
    if shows_content {
        page::not_stored(response)
    } else {
        response
    }
}

/// The page of one event.
pub(super) async fn event(
    context: PageContext,
    path: Result<Path<(String, String)>, PathRejection>,
    parameters: Result<Query<EventParameters>, QueryRejection>,
) -> Response {
    let Ok(Path((room, id))) = path else {
        return WebError::NotFound.into_page(&context);
    };
    let Some(login) = context.login().cloned() else {
        return login::required(&context);
    };
    let Ok(Query(parameters)) = parameters else {
        return invalid_parameters(&context);
    };
    let room = match Subject::new(&room, &login) {
        Ok(room) => room,
        Err(error) => return error.into_page(&context),
    };
    let (Some(id), Some(path)) = (EventId::parse(&id), link::event(room.id.as_str(), &id)) else {
        let text = "This is not an event ID of the form $name or $name:server.";
        return WebError::InvalidInput(text.to_owned()).into_page(&context);
    };
    let shows_content = parameters.content.is_some();
    let title = match shows_content {
        true => format!("Event {id}, with content"),
        false => format!("Event {id}"),
    };
    let info = match room.info(RoomTab::Messages, title) {
        Ok(info) => info,
        Err(error) => return WebError::from(error).into_page(&context),
    };
    let (room, shown_id) = (room.id, id.clone());
    let response = data::show(
        context,
        &info,
        format!("event {id}"),
        &format!("Loading event {id}"),
        |app, login| async move { app.client.event(login.token(), &id).await },
        move |stored: &StoredEvent| {
            let view = EventView {
                room: room.as_str(),
                id: shown_id.as_str(),
                server: login.server(),
                stored,
                shows_content,
                other_view: address(&path, None, Direction::Older, !shows_content),
            };
            let html = view.render()?;
            if shows_content && view.other_room().is_none() {
                info!(
                    user_id = login.user_id(),
                    room_id = %room,
                    event_id = %shown_id,
                    "content of an event shown"
                );
            }
            Ok(html)
        },
    );
    if shows_content {
        page::not_stored(response)
    } else {
        response
    }
}
