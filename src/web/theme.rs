//! Changes the theme and remembers the choice in a cookie.

use std::sync::Arc;

use axum::extract::rejection::FormRejection;
use axum::extract::{Form, State};
use axum::http::header::SET_COOKIE;
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use super::App;
use super::address::is_local;
use super::error::WebError;
use super::page::PageContext;

/// Name of the cookie that holds the chosen theme.
pub(super) const COOKIE_NAME: &str = "theme";
/// Longest cookie lifetime that browsers accept, 400 days.
const COOKIE_SECONDS: u32 = 400 * 24 * 60 * 60;

/// Fields of the form in the top line.
#[derive(Deserialize)]
pub(super) struct Choice {
    theme: String,
    return_to: String,
}

/// Sets the theme cookie and returns to the page the user came from.
pub(super) async fn change(
    State(app): State<Arc<App>>,
    context: PageContext,
    form: Result<Form<Choice>, FormRejection>,
) -> Response {
    let choice = match form {
        Ok(Form(choice)) => choice,
        Err(error) => {
            return WebError::InvalidInput(format!("{}.", error.body_text())).into_page(&context);
        }
    };
    let Some(theme) = app.assets.theme(&choice.theme) else {
        return WebError::InvalidInput("There is no such theme.".to_owned()).into_page(&context);
    };
    if !is_local(&choice.return_to) {
        return WebError::InvalidInput(
            "The return address is not a page of this service.".to_owned(),
        )
        .into_page(&context);
    }
    let secure = if app.config.public_url.is_https() {
        "; Secure"
    } else {
        ""
    };
    let cookie = format!(
        "{COOKIE_NAME}={theme}; Path=/; Max-Age={COOKIE_SECONDS}; SameSite=Lax; HttpOnly{secure}"
    );
    ([(SET_COOKIE, cookie)], Redirect::to(&choice.return_to)).into_response()
}
