//! Start page and the sections without data of their own.

use askama::Template;
use axum::http::StatusCode;
use axum::response::Response;

use super::error::{Problem, WebError};
use super::login;
use super::page::{self, PageContext, PageInfo};
use crate::view::actions::Notices;
use crate::view::{Reports, Section, Start};

/// The start page: who is logged in, and to which server.
pub(super) async fn start(context: PageContext) -> Response {
    let Some(login) = context.login().cloned() else {
        return login::required(&context);
    };
    let info = PageInfo {
        title: vec!["Start".to_owned()],
        section: None,
        intro: String::new(),
    };
    let app = context.app().clone();
    let failed = context.clone();
    page::streamed(&context, &info, "Loading server version", async move {
        let state = match app.client.server_state().await {
            Ok(state) => state,
            Err(error) => return Err(failed.problem("Loading the server version", &error).await),
        };
        let view = Start {
            user: login.user_id(),
            own_token: login.is_own_token(),
            homeserver: &app.config.homeserver.public_url.to_string(),
            version: &state.version,
        };
        view.render().map_err(|_| Problem::internal())
    })
}

/// Tells where abuse reports go, as the homeserver has no list of them.
pub(super) async fn reports(context: PageContext) -> Response {
    let Some(login) = context.login() else {
        return login::required(&context);
    };
    let info = PageInfo {
        title: vec![Section::Reports.label().to_owned()],
        section: Some(Section::Reports),
        intro: String::new(),
    };
    let admin_room = format!("#admins:{}", login.server());
    let view = Reports {
        admin_room: &admin_room,
    };
    match view.render() {
        Ok(html) => page::complete(&context, &info, StatusCode::OK, &html),
        Err(error) => WebError::from(error).into_page(&context),
    }
}

/// The results of the changes made in this login.
pub(super) async fn notices(context: PageContext) -> Response {
    let Some(login) = context.login() else {
        return login::required(&context);
    };
    let info = PageInfo {
        title: vec!["Notices".to_owned()],
        section: None,
        intro: String::new(),
    };
    let notices = login.notices().list();
    let view = Notices { notices: &notices };
    match view.render() {
        Ok(html) => page::complete(&context, &info, StatusCode::OK, &html),
        Err(error) => WebError::from(error).into_page(&context),
    }
}
