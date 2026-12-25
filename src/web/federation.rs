//! Other servers, and the pages of one of them.

use askama::Template;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::response::Response;

use super::data;
use super::error::WebError;
use super::list::invalid_parameters;
use super::login;
use super::page::{self, PageContext, PageInfo};
use super::room_list::with_names;
use super::whole_list::{ListParameters, SectionList, WholeList, contains};
use crate::tuwunel::Answer;
use crate::tuwunel::federation::Destination;
use crate::tuwunel::id::ServerName;
use crate::view::Section;
use crate::view::federation::{self as view, ServerTab};
use crate::view::room_names::{ROOMS, RoomRow, joined_rows};

/// The servers that share a room with this one or recently failed.
pub(super) async fn list(
    context: PageContext,
    parameters: Result<Query<ListParameters>, QueryRejection>,
) -> Response {
    let list = SectionList {
        section: Section::Federation,
        columns: view::LIST,
        activity: "Loading list of servers",
        matches: |server: &Destination, search| contains([Some(&*server.server)], search),
        is_cached: true,
    };
    list.show(
        context,
        parameters,
        |app, login| async move { app.client.destinations(login.token()).await },
        |list, _| view::List { list }.render(),
    )
}

/// Title, path and menu of a server's page.
fn info(name: &str, current: ServerTab, title: String) -> askama::Result<PageInfo> {
    Ok(PageInfo {
        title: vec![
            title,
            name.to_owned(),
            Section::Federation.label().to_owned(),
        ],
        section: Some(Section::Federation),
        intro: view::Intro { name, current }.render()?,
    })
}

/// Checks the name in an address. If there is nothing to ask the homeserver
/// for, returns the page to show instead.
fn subject(
    context: &PageContext,
    path: Result<Path<String>, PathRejection>,
) -> Result<ServerName, Box<Response>> {
    let Some(login) = context.login() else {
        return Err(Box::new(login::required(context)));
    };
    let Ok(Path(name)) = path else {
        return Err(Box::new(WebError::NotFound.into_page(context)));
    };
    let Some(server) = ServerName::parse(&name) else {
        let text = "This is not a server name of the form example.org or example.org:8448.";
        let error = WebError::InvalidInput(text.to_owned());
        return Err(Box::new(error.into_page(context)));
    };
    if name != login.server() {
        return Ok(server);
    }
    let info = PageInfo {
        title: vec![name.clone(), Section::Federation.label().to_owned()],
        section: Some(Section::Federation),
        intro: String::new(),
    };
    Err(Box::new(match (view::Own { name: &name }).render() {
        Ok(html) => page::complete(context, &info, StatusCode::OK, &html),
        Err(error) => WebError::from(error).into_page(context),
    }))
}

/// Whether a server can be reached.
pub(super) async fn state(
    context: PageContext,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    let server = match subject(&context, path) {
        Ok(server) => server,
        Err(response) => return *response,
    };
    let tab = ServerTab::State;
    let info = match info(server.as_str(), tab, tab.label().to_owned()) {
        Ok(info) => info,
        Err(error) => return WebError::from(error).into_page(&context),
    };
    data::show(
        context,
        &info,
        format!("server {server}"),
        &format!("Loading state of {server}"),
        |app, login| async move { app.client.destination(login.token(), &server).await },
        |server: &Destination| view::State { server }.render(),
    )
}

/// The rooms shared with a server.
pub(super) async fn rooms(
    context: PageContext,
    path: Result<Path<String>, PathRejection>,
    parameters: Result<Query<ListParameters>, QueryRejection>,
) -> Response {
    let server = match subject(&context, path) {
        Ok(server) => server,
        Err(response) => return *response,
    };
    let Ok(Query(parameters)) = parameters else {
        return invalid_parameters(&context);
    };
    // This list has no search form.
    let parameters = ListParameters {
        q: String::new(),
        ..parameters
    };
    let tab = ServerTab::Rooms;
    let path = tab.address(server.as_str());
    let Some(list) = WholeList::new(ROOMS, path, Vec::new(), parameters) else {
        return invalid_parameters(&context);
    };
    let info = match info(server.as_str(), tab, list.title(tab.label())) {
        Ok(info) => info,
        Err(error) => return WebError::from(error).into_page(&context),
    };
    data::show(
        context,
        &info,
        format!("server rooms {server}"),
        &format!("Loading rooms shared with {server} and the names of all rooms"),
        |app, login| async move {
            let rooms = app.client.shared_rooms(login.token(), &server);
            let Answer { value, size } = with_names(&app, &login, rooms).await?;
            let problem = value.problem().map(str::to_owned);
            Ok(Answer {
                value: (joined_rows(&value), problem),
                size,
            })
        },
        move |(rooms, problem): &(Vec<RoomRow>, Option<String>)| {
            view::Rooms {
                list: list.rows(rooms, |_| true),
                names_problem: problem.as_deref(),
            }
            .render()
        },
    )
}
