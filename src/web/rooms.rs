//! The pages of one room.

use std::collections::HashSet;
use std::future::Future;
use std::sync::Arc;

use askama::Template;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Path, Query};
use axum::response::Response;

use super::actions::rooms as actions;
use super::error::WebError;
use super::list::{invalid_parameters, with_position};
use super::login;
use super::messages;
use super::page::PageContext;
use super::subject::{Show, Subject, TabParameters, details_key};
use super::whole_list::{ListParameters, WholeList};
use super::{App, data};
use crate::auth::sessions::Login;
use crate::tuwunel::room::{Hierarchy, Room, RoomMedia};
use crate::tuwunel::{Answer, ApiError};
use crate::view::actions::Menu;
use crate::view::events::{STATE, State};
use crate::view::link;
use crate::view::pager::Pager;
use crate::view::rooms::{self as view, File, RoomTab};
use crate::view::table::{Column, Header, KeyOf};

/// Longest accepted position in the events or the hierarchy. The homeserver's
/// positions in a hierarchy grow with every part.
const MAX_POSITION: usize = 8000;

/// The main page of a room.
pub(super) async fn overview(
    context: PageContext,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    match path {
        Ok(Path(id)) => show_tab(context, &id, RoomTab::Overview, TabParameters::default()),
        Err(_) => WebError::NotFound.into_page(&context),
    }
}

/// The other pages of a room.
pub(super) async fn tab(
    context: PageContext,
    path: Result<Path<(String, String)>, PathRejection>,
    parameters: Result<Query<TabParameters>, QueryRejection>,
) -> Response {
    let Ok(Path((id, slug))) = path else {
        return WebError::NotFound.into_page(&context);
    };
    let Some(tab) = RoomTab::from_slug(&slug) else {
        return WebError::NotFound.into_page(&context);
    };
    match parameters {
        Ok(Query(parameters)) => show_tab(context, &id, tab, parameters),
        Err(_) if context.login().is_none() => login::required(&context),
        Err(_) => invalid_parameters(&context),
    }
}

/// The rooms below one, or why the homeserver does not list them.
type Listing = Result<Hierarchy, &'static str>;

/// tuwunel lists them only for some rooms, so its refusal is not a failure.
fn listing(answer: Result<Answer<Hierarchy>, ApiError>) -> Result<Answer<Listing>, ApiError> {
    let reason = match answer {
        Ok(Answer { value, size }) => {
            let value = Ok(value);
            return Ok(Answer { value, size });
        }
        Err(error) if error.has_code("M_NOT_FOUND") => {
            "The homeserver cannot list the rooms below this one. It does so only for rooms \
             in which it has members."
        }
        Err(error) if error.has_code("M_FORBIDDEN") => {
            "The homeserver does not list the rooms below this one. It refuses this for rooms \
             that only invited people can join, or that have their own join rule."
        }
        Err(error) => return Err(error),
    };
    Ok(Answer {
        value: Err(reason),
        size: 0,
    })
}

fn show_tab(
    context: PageContext,
    id: &str,
    tab: RoomTab,
    mut parameters: TabParameters,
) -> Response {
    let Some(login) = context.login().cloned() else {
        return login::required(&context);
    };
    let room = match Subject::new(id, &login) {
        Ok(room) => room,
        Err(error) => return error.into_page(&context),
    };
    parameters.from = parameters.from.filter(|from| !from.is_empty());
    if parameters
        .from
        .as_ref()
        .is_some_and(|from| from.len() > MAX_POSITION)
    {
        let text = format!("The position in the address is longer than {MAX_POSITION} bytes.");
        return WebError::InvalidInput(text).into_page(&context);
    }
    let server = login.server().to_owned();
    let id = room.id.clone();
    let page = TabPage {
        context,
        room,
        tab,
        parameters,
    };
    match tab {
        RoomTab::Overview => page.show(
            |app, login| async move { app.client.room(login.token(), &id).await },
            move |room: &Room| {
                let server = &server;
                view::Overview { room, server }.render()
            },
        ),
        RoomTab::Members => {
            let show = page.parameters.show;
            let other_view = with_position(
                &tab.address(id.as_str()),
                show.other().parameters().to_vec(),
                &page.parameters.sort,
                1,
            );
            let own_server = server.clone();
            page.show_table_part(
                show.label(),
                show.parameters(),
                view::MEMBERS,
                move |id: &String| show.includes(id, &own_server),
                |app, login| async move { app.client.members(login.token(), &id).await },
                move |members, headers, pager| {
                    view::Members {
                        server: &server,
                        only_local: show == Show::Local,
                        other_view: &other_view,
                        headers,
                        members,
                        pager,
                    }
                    .render()
                },
            )
        }
        RoomTab::State => {
            let room = id.clone();
            page.show_table(
                STATE,
                |app, login| async move { app.client.room_state(login.token(), &id).await },
                move |events, headers, pager| {
                    State {
                        room: room.as_str(),
                        server: &server,
                        headers,
                        events,
                        pager,
                    }
                    .render()
                },
            )
        }
        RoomTab::Messages => messages::show(page.context, &page.room, &page.parameters),
        RoomTab::Media => page.show_table(
            view::MEDIA,
            |app, login| async move {
                let answer = app.client.room_media(login.token(), &id).await?;
                Ok(Answer {
                    value: files(answer.value),
                    size: answer.size,
                })
            },
            |files, headers, pager| {
                view::Media {
                    headers,
                    files,
                    pager,
                }
                .render()
            },
        ),
        RoomTab::Hierarchy => {
            let from = page.parameters.from.clone();
            let path = tab.address(id.as_str());
            let first = from.is_some().then(|| path.clone());
            page.show(
                |app, login| async move {
                    let client = &app.client;
                    let answer = client.hierarchy(login.token(), &id, from.as_deref()).await;
                    listing(answer)
                },
                move |listing: &Listing| {
                    let hierarchy = match listing {
                        Ok(hierarchy) => hierarchy,
                        Err(reason) => return view::HierarchyView::refused(reason).render(),
                    };
                    let next = hierarchy.next_batch.as_deref();
                    let next = next.map(|from| link::with_query(&path, &[("from", from)]));
                    view::HierarchyView::new(hierarchy, first, next).render()
                },
            )
        }
        RoomTab::Actions => {
            let info = match page.room.info(tab, tab.label().to_owned()) {
                Ok(info) => info,
                Err(error) => return WebError::from(error).into_page(&page.context),
            };
            let activity = page.activity();
            data::show_uncached(
                page.context,
                &info,
                &activity,
                |app, login| async move { app.client.room(login.token(), &id).await },
                |room: &Room| {
                    let choices = actions::choices(room);
                    Menu { choices: &choices }.render()
                },
            )
        }
        RoomTab::Extremities => {
            let room = id.clone();
            page.show_table(
                view::EXTREMITIES,
                |app, login| async move { app.client.forward_extremities(login.token(), &id).await },
                move |events, headers, pager| {
                    view::Extremities {
                        room: room.as_str(),
                        headers,
                        events,
                        pager,
                    }
                    .render()
                },
            )
        }
    }
}

/// The files of a room without repetitions, those of this server first.
fn files(media: RoomMedia) -> Vec<File> {
    let local = media.local.into_iter().map(|address| (address, true));
    let remote = media.remote.into_iter().map(|address| (address, false));
    let mut seen = HashSet::new();
    local
        .chain(remote)
        .filter(|(address, _)| seen.insert(address.clone()))
        .map(|(address, is_local)| File { address, is_local })
        .collect()
}

/// A page of a room that is made from one answer.
struct TabPage {
    context: PageContext,
    room: Subject,
    tab: RoomTab,
    parameters: TabParameters,
}

impl TabPage {
    fn key(&self) -> String {
        match (self.tab, &self.parameters.from) {
            (RoomTab::Overview, _) => details_key(&self.room.id),
            (RoomTab::Hierarchy, Some(from)) => format!("room hierarchy {} {from}", self.room.id),
            (tab, _) => format!("room {} {}", tab.slug(), self.room.id),
        }
    }

    fn activity(&self) -> String {
        let label = self.tab.label().to_lowercase();
        format!("Loading {label} of {}", self.room.id)
    }

    fn show<T, F>(
        self,
        fetch: impl FnOnce(Arc<App>, Arc<Login>) -> F,
        render: impl FnOnce(&T) -> askama::Result<String> + Send + 'static,
    ) -> Response
    where
        T: Send + Sync + 'static,
        F: Future<Output = Result<Answer<T>, ApiError>> + Send + 'static,
    {
        let mut title = self.tab.label().to_owned();
        if let (RoomTab::Hierarchy, Some(from)) = (self.tab, &self.parameters.from) {
            title += &format!(", from {from}");
        }
        self.show_titled(title, fetch, render)
    }

    fn show_titled<T, F>(
        self,
        title: String,
        fetch: impl FnOnce(Arc<App>, Arc<Login>) -> F,
        render: impl FnOnce(&T) -> askama::Result<String> + Send + 'static,
    ) -> Response
    where
        T: Send + Sync + 'static,
        F: Future<Output = Result<Answer<T>, ApiError>> + Send + 'static,
    {
        let info = match self.room.info(self.tab, title) {
            Ok(info) => info,
            Err(error) => return WebError::from(error).into_page(&self.context),
        };
        let (key, activity) = (self.key(), self.activity());
        data::show(self.context, &info, key, &activity, fetch, render)
    }

    /// Shows one page of a table that is loaded completely, and sorted here.
    fn show_table<R, F>(
        self,
        columns: &'static [Column<KeyOf<R>>],
        fetch: impl FnOnce(Arc<App>, Arc<Login>) -> F,
        render: impl FnOnce(Vec<&R>, &[Header], Pager) -> askama::Result<String> + Send + 'static,
    ) -> Response
    where
        R: Send + Sync + 'static,
        F: Future<Output = Result<Answer<Vec<R>>, ApiError>> + Send + 'static,
    {
        let label = self.tab.label();
        self.show_table_part(label, &[], columns, |_| true, fetch, render)
    }

    /// Like [`Self::show_table`], with only those rows for which `includes` is
    /// true. `label` starts the title, and `parameters` select the same rows in
    /// addresses.
    fn show_table_part<R, F>(
        self,
        label: &str,
        parameters: &'static [(&'static str, &'static str)],
        columns: &'static [Column<KeyOf<R>>],
        includes: impl Fn(&R) -> bool + Send + 'static,
        fetch: impl FnOnce(Arc<App>, Arc<Login>) -> F,
        render: impl FnOnce(Vec<&R>, &[Header], Pager) -> askama::Result<String> + Send + 'static,
    ) -> Response
    where
        R: Send + Sync + 'static,
        F: Future<Output = Result<Answer<Vec<R>>, ApiError>> + Send + 'static,
    {
        let path = self.tab.address(self.room.id.as_str());
        let selection = parameters
            .iter()
            .map(|(name, value)| (*name, (*value).to_owned()));
        let position = ListParameters {
            q: String::new(),
            sort: self.parameters.sort.clone(),
            page: self.parameters.page,
        };
        let Some(list) = WholeList::new(columns, path, selection.collect(), position) else {
            return invalid_parameters(&self.context);
        };
        self.show_titled(list.title(label), fetch, move |rows: &Vec<R>| {
            let rows = list.rows(rows, includes);
            render(rows.shown, rows.headers, rows.pager)
        })
    }
}
