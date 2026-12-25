//! Filters for use in templates.

use std::fmt::Display;

use askama::{Result, Values};

use super::format;

/// Makes invisible and direction-changing characters visible. To be used on
/// every text that comes from users of the homeserver.
#[askama::filter_fn]
pub(super) fn visible(text: impl Display, _: &dyn Values) -> Result<String> {
    Ok(format::visible(&text.to_string()))
}

/// The value of a form field, sent back unchanged. To be used with `safe`.
#[askama::filter_fn]
pub(super) fn form_value(text: impl Display, _: &dyn Values) -> Result<String> {
    Ok(format::form_value(&text.to_string()))
}
