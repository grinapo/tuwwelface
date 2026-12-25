//! Room list, and the names of all rooms for other pages.

use std::future::Future;
use std::sync::Arc;

use askama::Template;
use axum::extract::Query;
use axum::extract::rejection::QueryRejection;
use axum::response::{IntoResponse, Redirect, Response};
use futures_util::future::join;
use serde::Deserialize;
use tracing::warn;

use super::filtered_list::{Filter, FilteredParameters};
use super::list::{self, PER_PAGE, invalid_parameters, offset};
use super::page::PageContext;
use super::{App, data};
use crate::auth::sessions::Login;
use crate::tuwunel::id::RoomId;
use crate::tuwunel::room::{RoomEntry, RoomList, RoomQuery};
use crate::tuwunel::{Answer, ApiError, NO_LIMIT};
use crate::view::room_names::WithNames;
use crate::view::rooms::{self as view, ListOrder};
use crate::view::table::{KeyOf, Table, sorted};
use crate::view::{Section, link};

/// Which rooms to list.
#[derive(Clone, Copy, Default, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Show {
    #[default]
    All,
    Published,
    Used,
    Empty,
    Spaces,
}

impl Filter for Show {
    const ALL: &'static [Self] = &[
        Self::All,
        Self::Published,
        Self::Used,
        Self::Empty,
        Self::Spaces,
    ];

    /// Name in addresses and label.
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::All => ("all", "All rooms"),
            Self::Published => ("published", "Rooms in the directory"),
            Self::Used => ("used", "Rooms with local members"),
            Self::Empty => ("empty", "Rooms without local members"),
            Self::Spaces => ("spaces", "Spaces"),
        }
    }
}

type ListTable = Table<ListOrder>;

/// Parameters of the room list.
pub(super) type ListParameters = FilteredParameters<Show>;

impl ListParameters {
    /// Whether the complete list is needed: to sort it here, or to pick the
    /// spaces, which the homeserver cannot do.
    fn is_complete(&self, table: &ListTable) -> bool {
        self.show == Show::Spaces || own_key(table).is_some()
    }

    /// What to ask for.
    fn query(&self, table: &ListTable) -> RoomQuery {
        let complete = self.is_complete(table);
        RoomQuery {
            search: self.q.clone(),
            published: (self.show == Show::Published).then_some(true),
            empty: match self.show {
                Show::All | Show::Published | Show::Spaces => None,
                Show::Used => Some(false),
                Show::Empty => Some(true),
            },
            sort: table.sort.and_then(|sort| match sort.column.by {
                ListOrder::Server(order) => Some((order, sort.descending)),
                ListOrder::Here(_) => None,
            }),
            from: if complete { 0 } else { offset(self.page()) },
            limit: if complete { NO_LIMIT } else { PER_PAGE.into() },
        }
    }

    fn render(&self, table: &ListTable, rooms: &RoomList) -> askama::Result<String> {
        let (rows, total) = if self.show == Show::Spaces {
            self.spaces(table, rooms)
        } else {
            (self.rows(&rooms.rooms, own_key(table)), rooms.total)
        };
        view::List {
            search: &self.q,
            show: &self.choices(),
            sort: &self.sort,
            headers: &table.headers,
            pager: self.pager(Section::Rooms, rows.len(), total),
            rooms: rows,
        }
        .render()
    }

    /// The spaces on this page and the number of all spaces, out of the
    /// complete list.
    fn spaces<'a>(&self, table: &ListTable, rooms: &'a RoomList) -> (Vec<&'a RoomEntry>, u64) {
        let spaces = rooms.rooms.iter().filter(|room| room.is_space());
        // Otherwise the order of the homeserver is kept.
        let spaces = match own_key(table) {
            Some((key, descending)) => sorted(spaces, key, descending),
            None => spaces.collect(),
        };
        let total = spaces.len() as u64;
        (list::part(spaces, self.page()), total)
    }
}

/// Key and direction, if the list is sorted here and not by the homeserver.
fn own_key(table: &ListTable) -> Option<(KeyOf<RoomEntry>, bool)> {
    let sort = table.sort?;
    match sort.column.by {
        ListOrder::Here(key) => Some((key, sort.descending)),
        ListOrder::Server(_) => None,
    }
}

fn list_key(query: &RoomQuery) -> String {
    format!("rooms {query:?}")
}

/// The room list.
pub(super) async fn list(
    context: PageContext,
    parameters: Result<Query<ListParameters>, QueryRejection>,
) -> Response {
    let parameters = match ListParameters::checked(&context, parameters) {
        Ok(parameters) => parameters,
        Err(response) => return *response,
    };
    // tuwunel changes the search text to lower case but not the IDs, so it does
    // not find most rooms by ID.
    if RoomId::parse(&parameters.q).is_some() {
        return Redirect::to(&link::room(&parameters.q)).into_response();
    }
    let address = |sort: &str| parameters.address(Section::Rooms, sort, 1);
    let Some(table) = Table::new(view::LIST, &parameters.sort, address) else {
        return invalid_parameters(&context);
    };
    let query = parameters.query(&table);
    let activity = if parameters.show == Show::Spaces {
        "Loading all rooms to find the spaces"
    } else if own_key(&table).is_some() {
        "Loading all rooms to sort them"
    } else {
        "Loading room list"
    };
    let info = parameters.info(Section::Rooms, &table.title());
    data::show(
        context,
        &info,
        list_key(&query),
        activity,
        |app, login| async move { app.client.rooms(login.token(), &query).await },
        move |list: &RoomList| parameters.render(&table, list),
    )
}

/// Adds the names of all rooms to an answer that contains room IDs.
///
/// The homeserver has no request for the names of some rooms. The complete list
/// costs it as much as a part of it, and is kept for the next pages. Without
/// the names, the answer is still useful.
pub(super) async fn with_names<T>(
    app: &App,
    login: &Login,
    fetch: impl Future<Output = Result<Answer<T>, ApiError>>,
) -> Result<Answer<WithNames<T>>, ApiError> {
    let (answer, rooms) = join(fetch, all_rooms(app, login)).await;
    let answer = answer?;
    Ok(Answer {
        value: WithNames::new(answer.value, rooms),
        size: answer.size,
    })
}

async fn all_rooms(app: &App, login: &Login) -> Result<Arc<RoomList>, String> {
    let query = RoomQuery::complete();
    let key = list_key(&query);
    if let Some(cached) = login.cache().get(&key) {
        return Ok(cached.value);
    }
    let since = login.cache().generation();
    match app.client.rooms(login.token(), &query).await {
        Ok(answer) => Ok(login.cache().put(since, key, answer)),
        Err(error) => {
            warn!(user_id = login.user_id(), %error, "loading the names of rooms failed");
            Err(error.to_string())
        }
    }
}
