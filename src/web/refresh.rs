//! Drops the cached answers, so that the page is loaded from the homeserver.

use axum::extract::Form;
use axum::extract::rejection::FormRejection;
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use super::address::local_or_start;
use super::error::WebError;
use super::page::PageContext;

/// Fields of the form in the top line.
#[derive(Deserialize)]
pub(super) struct Target {
    return_to: String,
}

/// Forgets what is cached for this login and returns to the page.
pub(super) async fn refresh(
    context: PageContext,
    form: Result<Form<Target>, FormRejection>,
) -> Response {
    let target = match form {
        Ok(Form(target)) => target,
        Err(error) => {
            return WebError::InvalidInput(format!("{}.", error.body_text())).into_page(&context);
        }
    };
    if let Some(login) = context.login() {
        login.cache().clear();
    }
    Redirect::to(local_or_start(&target.return_to)).into_response()
}
