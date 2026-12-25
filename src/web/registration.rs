//! Registration tokens.
//!
//! There is no page for a single token: its address would contain the token,
//! and end up in logs and in the history of the browser.

use askama::Template;
use axum::extract::Query;
use axum::extract::rejection::QueryRejection;
use axum::response::Response;

use super::page::{self, PageContext};
use super::whole_list::{ListParameters, SectionList};
use crate::view::Section;
use crate::view::registration as view;

/// The valid tokens. They cannot be searched, as the search text would be part
/// of the address.
pub(super) async fn list(
    context: PageContext,
    parameters: Result<Query<ListParameters>, QueryRejection>,
) -> Response {
    let parameters = parameters.map(|Query(parameters)| {
        Query(ListParameters {
            q: String::new(),
            ..parameters
        })
    });
    let list = SectionList {
        section: Section::Tokens,
        columns: view::LIST,
        activity: "Loading registration tokens",
        matches: |_, _| true,
        is_cached: true,
    };
    let response = list.show(
        context,
        parameters,
        |app, login| async move { app.client.registration_tokens(login.token()).await },
        |list, _| view::List { list }.render(),
    );
    page::not_stored(response)
}
