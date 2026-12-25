//! Use of space by uploaded files, and the page of one file.

use askama::Template;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Path, Query};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use super::address::Reveal;
use super::data;
use super::error::WebError;
use super::list::invalid_parameters;
use super::login;
use super::page::{PageContext, PageInfo};
use super::whole_list::{ListParameters, SectionList, contains};
use crate::tuwunel::id::MediaId;
use crate::tuwunel::media::{MediaDetails, MediaUse};
use crate::view::media::{self as view, Preview};
use crate::view::{Section, link};

/// Parameters of the form that leads to a file.
#[derive(Deserialize)]
pub(super) struct FindParameters {
    address: String,
}

/// Parameters of the page of a file.
#[derive(Deserialize)]
pub(super) struct FileParameters {
    preview: Option<Reveal>,
}

/// The users who uploaded files. The homeserver has no list of all files.
pub(super) async fn list(
    context: PageContext,
    parameters: Result<Query<ListParameters>, QueryRejection>,
) -> Response {
    let list = SectionList {
        section: Section::Media,
        columns: view::USE,
        activity: "Loading use of space by media",
        matches: |user: &MediaUse, search| {
            contains([Some(&*user.user_id), user.displayname.as_deref()], search)
        },
        is_cached: true,
    };
    list.show(
        context,
        parameters,
        |app, login| async move { app.client.media_use(login.token()).await },
        |list, _| view::List { list }.render(),
    )
}

/// The file with an address such as `mxc://server/id`. The server can be left
/// out for files of `own_server`.
fn parse_address(address: &str, own_server: &str) -> Option<MediaId> {
    let address = address.trim();
    let complete = address.strip_prefix("mxc://");
    match complete.unwrap_or(address).split_once('/') {
        // Probably a web address.
        Some((_, id)) if id.contains('/') => None,
        Some((server, id)) => MediaId::new(server, id),
        None if complete.is_some() => None,
        None => MediaId::new(own_server, address),
    }
}

/// Leads from the form to the page of a file.
pub(super) async fn find(
    context: PageContext,
    parameters: Result<Query<FindParameters>, QueryRejection>,
) -> Response {
    let Some(login) = context.login() else {
        return login::required(&context);
    };
    let Ok(Query(FindParameters { address })) = parameters else {
        return invalid_parameters(&context);
    };
    match parse_address(&address, login.server()) {
        Some(file) => Redirect::to(&link::media(file.server.as_str(), file.id())).into_response(),
        None => invalid_file().into_page(&context),
    }
}

pub(super) fn invalid_file() -> WebError {
    let text = "This is not the address of a file of the form mxc://server/id.";
    WebError::InvalidInput(text.to_owned())
}

/// The page of a file.
pub(super) async fn file(
    context: PageContext,
    path: Result<Path<(String, String)>, PathRejection>,
    parameters: Result<Query<FileParameters>, QueryRejection>,
) -> Response {
    let Some(login) = context.login().cloned() else {
        return login::required(&context);
    };
    let Ok(Path((server, id))) = path else {
        return WebError::NotFound.into_page(&context);
    };
    let Some(file) = MediaId::new(&server, &id) else {
        return invalid_file().into_page(&context);
    };
    let Ok(Query(FileParameters { preview })) = parameters else {
        return invalid_parameters(&context);
    };
    let is_local = server == login.server();
    let intro = view::Intro {
        file: &file,
        is_local,
    };
    let info = PageInfo {
        title: vec![format!("{server}/{id}"), Section::Media.label().to_owned()],
        section: Some(Section::Media),
        intro: match intro.render() {
            Ok(intro) => intro,
            Err(error) => return WebError::from(error).into_page(&context),
        },
    };
    let key = format!("file {file}");
    let activity = format!("Loading details of {file}");
    let requested = file.clone();
    data::show(
        context,
        &info,
        key,
        &activity,
        |app, login| async move { app.client.media(login.token(), &requested).await },
        move |details: &MediaDetails| {
            let preview = match (view::is_picture(&details.media_type), preview) {
                (false, _) => Preview::None,
                (true, None) if !is_local => Preview::Offered,
                (true, _) => Preview::Shown,
            };
            view::File {
                file: &file,
                address: &link::media(file.server.as_str(), file.id()),
                details,
                server: login.server(),
                preview,
            }
            .render()
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_of_files_are_understood() {
        let parse = |address| parse_address(address, "own.x").map(|file| file.to_string());
        for (address, expected) in [
            (" mxc://a.x/b ", "mxc://a.x/b"),
            ("a.x/b", "mxc://a.x/b"),
            ("b", "mxc://own.x/b"),
        ] {
            assert_eq!(parse(address).as_deref(), Some(expected), "{address:?}");
        }
        for bad in [
            "",
            "mxc://",
            "mxc://a.x",
            "mxc://a.x/",
            "https://a.x/b",
            "a.x/..",
        ] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }
}
