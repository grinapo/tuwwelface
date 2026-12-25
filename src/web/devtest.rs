//! The page that starts measurements of the homeserver. It exists only if the
//! program was started for them.

use askama::Template;
use axum::extract::Form;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use super::error::WebError;
use super::login;
use super::page::{self, PageContext, PageInfo};
use crate::measure;
use crate::view::DevTest;

/// What the form of the page sends.
#[derive(Deserialize)]
pub(super) struct Start {
    #[serde(default)]
    messages: bool,
}

/// The page with the button.
pub(super) async fn page(context: PageContext) -> Response {
    let Some(measurements) = &context.app().measurements else {
        return WebError::NotFound.into_page(&context);
    };
    if context.login().is_none() {
        return login::required(&context);
    }
    let info = PageInfo {
        title: vec!["Measurements".to_owned()],
        section: None,
        intro: String::new(),
    };
    let view = DevTest {
        file: &measurements.path().display().to_string(),
        running: measurements.is_running(),
    };
    match view.render() {
        Ok(html) => page::complete(&context, &info, StatusCode::OK, &html),
        Err(error) => WebError::from(error).into_page(&context),
    }
}

/// Starts the measurements, unless they are running. They go on in the
/// background, and are listed in the status line.
pub(super) async fn start(context: PageContext, Form(form): Form<Start>) -> Response {
    let app = context.app().clone();
    if app.measurements.is_none() {
        return WebError::NotFound.into_page(&context);
    }
    let Some(login) = context.login().cloned() else {
        return login::required(&context);
    };
    let (started, is_started) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let Some(measurements) = &app.measurements else {
            return;
        };
        let Some(_run) = measurements.start() else {
            return;
        };
        let _running = login.activity().begin("Measuring the homeserver");
        // The page that follows shows that it is running.
        let _ = started.send(());
        let (token, server) = (login.token(), login.server());
        measure::run(measurements, &app.client, token, server, form.messages).await;
    });
    // It fails if a run is going on already, which the page shows too.
    let _ = is_started.await;
    Redirect::to("/devtest").into_response()
}
