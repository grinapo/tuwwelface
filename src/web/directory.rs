//! The room directory.

use askama::Template;
use axum::extract::Query;
use axum::extract::rejection::QueryRejection;
use axum::response::Response;

use super::page::PageContext;
use super::whole_list::{ListParameters, SectionList, contains};
use crate::tuwunel::directory::PublicRoom;
use crate::view::Section;
use crate::view::directory as view;

/// The rooms published by the homeserver.
pub(super) async fn list(
    context: PageContext,
    parameters: Result<Query<ListParameters>, QueryRejection>,
) -> Response {
    let list = SectionList {
        section: Section::Directory,
        columns: view::LIST,
        activity: "Loading room directory",
        matches: |room: &PublicRoom, search| {
            let texts = [&room.name, &room.canonical_alias, &room.topic];
            let texts = texts.into_iter().map(Option::as_deref);
            contains(texts.chain([Some(&*room.room_id)]), search)
        },
        is_cached: true,
    };
    list.show(
        context,
        parameters,
        |app, login| async move { app.client.public_rooms(login.token()).await },
        |list, _| view::List { list }.render(),
    )
}
