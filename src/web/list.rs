//! What all pages with long lists have in common: page size, position in the
//! address and in the title.

use std::num::NonZeroU32;

use axum::response::Response;

use super::error::WebError;
use super::page::PageContext;
use crate::view::link;

/// Number of rows on one page of a list.
pub(super) const PER_PAGE: u32 = 100;
/// Longest accepted search text; Matrix IDs have at most 255 bytes.
pub(super) const MAX_SEARCH: usize = 255;

/// The page number from an address, or the first page.
pub(super) fn number(page: Option<NonZeroU32>) -> u32 {
    page.map_or(1, NonZeroU32::get)
}

/// Number of rows before a page.
pub(super) fn offset(page: u32) -> u64 {
    u64::from(page - 1) * u64::from(PER_PAGE)
}

/// The rows of one page.
pub(super) fn part<T>(rows: Vec<T>, page: u32) -> Vec<T> {
    let start = usize::try_from(offset(page)).unwrap_or(usize::MAX);
    let rows = rows.into_iter().skip(start);
    rows.take(PER_PAGE as usize).collect()
}

/// An address with order and page added to other parameters, without defaults.
pub(super) fn with_position(
    path: &str,
    parameters: Vec<(&str, &str)>,
    sort: &str,
    page: u32,
) -> String {
    let page = page.to_string();
    let mut parameters = parameters;
    if !sort.is_empty() {
        parameters.push(("sort", sort));
    }
    if page != "1" {
        parameters.push(("page", &page));
    }
    link::with_query(path, &parameters)
}

/// Adds the page number to a title, except on the first page.
pub(super) fn with_page(title: String, page: u32) -> String {
    match page {
        1 => title,
        _ => format!("{title}, page {page}"),
    }
}

/// Refuses an address with unknown or malformed parameters.
pub(super) fn invalid_parameters(context: &PageContext) -> Response {
    let text = "The address contains parameters that this page does not know.";
    WebError::InvalidInput(text.to_owned()).into_page(context)
}
