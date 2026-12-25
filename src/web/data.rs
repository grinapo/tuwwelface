//! Pages made from one answer of the homeserver.

use std::future::Future;
use std::sync::Arc;

use axum::http::StatusCode;
use axum::response::Response;
use tracing::{error, warn};

use super::App;
use super::error::{Problem, WebError};
use super::login;
use super::page::{self, PageContext, PageInfo};
use crate::auth::sessions::Login;
use crate::tuwunel::{Answer, ApiError};

/// Shows a page from a recent answer if there is one. Otherwise the page starts
/// at once and its content follows when the homeserver answers.
///
/// `key` identifies the answer among those of the same login. `activity` names
/// what is being waited for, such as "Loading room list".
pub(super) fn show<T, F>(
    context: PageContext,
    info: &PageInfo,
    key: String,
    activity: &str,
    fetch: impl FnOnce(Arc<App>, Arc<Login>) -> F,
    render: impl FnOnce(&T) -> askama::Result<String> + Send + 'static,
) -> Response
where
    T: Send + Sync + 'static,
    F: Future<Output = Result<Answer<T>, ApiError>> + Send + 'static,
{
    let Some(login) = context.login().cloned() else {
        return login::required(&context);
    };
    if !context.wants_new_data()
        && let Some(cached) = login.cache().get(&key)
    {
        return match render(&cached.value) {
            Ok(html) => {
                let context = context.with_data_from(cached.time);
                page::complete(&context, info, StatusCode::OK, &html)
            }
            Err(error) => WebError::from(error).into_page(&context),
        };
    }
    load(context, info, login, Some(key), activity, fetch, render)
}

/// Like [`show`], but always asks the homeserver, for data that must not be
/// old.
pub(super) fn show_uncached<T, F>(
    context: PageContext,
    info: &PageInfo,
    activity: &str,
    fetch: impl FnOnce(Arc<App>, Arc<Login>) -> F,
    render: impl FnOnce(&T) -> askama::Result<String> + Send + 'static,
) -> Response
where
    T: Send + Sync + 'static,
    F: Future<Output = Result<Answer<T>, ApiError>> + Send + 'static,
{
    match context.login().cloned() {
        Some(login) => load(context, info, login, None, activity, fetch, render),
        None => login::required(&context),
    }
}

/// Asks the homeserver, and keeps the answer if there is a key for it.
fn load<T, F>(
    context: PageContext,
    info: &PageInfo,
    login: Arc<Login>,
    key: Option<String>,
    activity: &str,
    fetch: impl FnOnce(Arc<App>, Arc<Login>) -> F,
    render: impl FnOnce(&T) -> askama::Result<String> + Send + 'static,
) -> Response
where
    T: Send + Sync + 'static,
    F: Future<Output = Result<Answer<T>, ApiError>> + Send + 'static,
{
    let since = login.cache().generation();
    let fetch = fetch(context.app().clone(), login.clone());
    let attempted = activity.to_owned();
    let failed = context.clone();
    page::streamed(&context, info, activity, async move {
        let answer = match fetch.await {
            Ok(answer) => answer,
            Err(error) => {
                warn!(user_id = login.user_id(), %error, "{attempted} failed");
                return Err(failed.problem(&attempted, &error).await);
            }
        };
        let value = match key {
            Some(key) => login.cache().put(since, key, answer),
            None => Arc::new(answer.value),
        };
        render(&value).map_err(|error| {
            error!(%error, "cannot render a page");
            Problem::internal()
        })
    })
}
