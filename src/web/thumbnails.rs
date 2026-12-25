//! Thumbnails of uploaded files, passed on from the homeserver.
//!
//! Anybody can upload anything, so only content that is recognised as a picture
//! is passed on, and the browser is told to treat it as nothing else. The
//! original files are never served from here.

use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Path, Query};
use axum::http::HeaderMap;
use axum::http::header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use tracing::{info, warn};

use super::error::WebError;
use super::list::invalid_parameters;
use super::login;
use super::media::invalid_file;
use super::page::PageContext;
use super::security;
use crate::tuwunel::id::MediaId;
use crate::tuwunel::media::ThumbnailSize;

/// Forbids everything, also if the picture is opened as a page of its own.
const POLICY: &str = "default-src 'none'; sandbox";
/// Browsers may keep pictures as long as this service keeps answers.
const CACHE: &str = "private, max-age=300";

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Size {
    Small,
    Large,
}

/// Parameters of a thumbnail.
#[derive(Deserialize)]
pub(super) struct Parameters {
    size: Size,
}

/// Sends a thumbnail, or leads to an icon if there is none.
pub(super) async fn show(
    context: PageContext,
    headers: HeaderMap,
    path: Result<Path<(String, String)>, PathRejection>,
    parameters: Result<Query<Parameters>, QueryRejection>,
) -> Response {
    let Some(login) = context.login() else {
        return login::required(&context);
    };
    if !security::is_own_picture_request(&headers) {
        warn!(
            user_id = login.user_id(),
            "thumbnail refused: not requested by this service's own pages"
        );
        return WebError::CrossSite.into_page(&context);
    }
    let Ok(Path((server, id))) = path else {
        return WebError::NotFound.into_page(&context);
    };
    let Some(file) = MediaId::new(&server, &id) else {
        return invalid_file().into_page(&context);
    };
    let Ok(Query(Parameters { size })) = parameters else {
        return invalid_parameters(&context);
    };
    let app = context.app();
    // The small ones are too many to be listed one by one.
    let (size, _running) = match size {
        Size::Small => (ThumbnailSize::Small, None),
        Size::Large => {
            let running = login
                .activity()
                .begin(&format!("Loading preview of {file}"));
            (ThumbnailSize::Large, Some(running))
        }
    };
    match app.client.thumbnail(login.token(), &file, size).await {
        Ok(thumbnail) => {
            info!(user_id = login.user_id(), %file, "thumbnail shown");
            let headers = [
                (CONTENT_TYPE, thumbnail.content_type),
                (CONTENT_SECURITY_POLICY, POLICY),
                (CACHE_CONTROL, CACHE),
            ];
            (headers, thumbnail.content).into_response()
        }
        Err(error) => {
            warn!(user_id = login.user_id(), %file, %error, "no thumbnail");
            Redirect::to(&app.assets.no_preview()).into_response()
        }
    }
}
