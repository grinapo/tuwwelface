//! Lists that are loaded completely, and searched, sorted and divided into
//! pages here.
//!
//! The homeserver computes its lists completely for every request, so a part
//! costs it as much as the whole. With the whole one in the cache, searching,
//! sorting and turning pages need no further request.

use std::future::Future;
use std::num::NonZeroU32;
use std::sync::Arc;

use axum::extract::Query;
use axum::extract::rejection::QueryRejection;
use axum::response::Response;
use serde::Deserialize;

use super::error::WebError;
use super::list::{self, MAX_SEARCH, PER_PAGE, invalid_parameters, with_page, with_position};
use super::login;
use super::page::{PageContext, PageInfo};
use super::{App, data};
use crate::auth::sessions::Login;
use crate::tuwunel::{Answer, ApiError};
use crate::view::pager::Pager;
use crate::view::table::{Column, KeyOf, Rows, Table};
use crate::view::{Section, link};

/// Parameters in the address of a list.
#[derive(Clone, Default, Deserialize)]
pub(super) struct ListParameters {
    #[serde(default)]
    pub q: String,
    #[serde(default)]
    pub sort: String,
    pub page: Option<NonZeroU32>,
}

/// What is shown of a list: its order, its page and which rows belong to it.
pub(super) struct WholeList<R: 'static> {
    table: Table<KeyOf<R>>,
    path: String,
    /// Parameters that select rows, without defaults.
    selection: Vec<(&'static str, String)>,
    search: String,
    sort: String,
    page: u32,
}

fn address(path: &str, selection: &[(&'static str, String)], sort: &str, page: u32) -> String {
    let selection = selection
        .iter()
        .map(|(name, value)| (*name, value.as_str()));
    with_position(path, selection.collect(), sort, page)
}

impl<R> WholeList<R> {
    /// Returns nothing if there is no column as given in `parameters`. The
    /// search text is kept in addresses, but it is up to the caller of
    /// [`Self::rows`] to apply it.
    pub(super) fn new(
        columns: &'static [Column<KeyOf<R>>],
        path: String,
        mut selection: Vec<(&'static str, String)>,
        parameters: ListParameters,
    ) -> Option<Self> {
        let ListParameters { q, sort, page } = parameters;
        if !q.is_empty() {
            selection.push(("q", q.clone()));
        }
        let table = Table::new(columns, &sort, |sort| address(&path, &selection, sort, 1))?;
        Some(Self {
            table,
            path,
            selection,
            search: q,
            sort,
            page: list::number(page),
        })
    }

    /// Title of the page, starting with `label`.
    pub(super) fn title(&self, label: &str) -> String {
        let mut title = label.to_owned();
        if !self.search.is_empty() {
            title += &format!(" matching \"{}\"", self.search);
        }
        with_page(title + &self.table.title(), self.page)
    }

    /// The rows to show, out of those for which `includes` is true.
    pub(super) fn rows<'a>(&'a self, all: &'a [R], includes: impl Fn(&R) -> bool) -> Rows<'a, R> {
        // Filtering first leaves less to sort.
        let rows = self.table.sorted(all.iter().filter(|row| includes(row)));
        let total = rows.len() as u64;
        let shown = list::part(rows, self.page);
        let pager = Pager::new(self.page, PER_PAGE, shown.len(), total, |page| {
            address(&self.path, &self.selection, &self.sort, page)
        });
        Rows {
            search: &self.search,
            sort: &self.sort,
            headers: &self.table.headers,
            shown,
            pager,
        }
    }
}

/// The main list of a section.
pub(super) struct SectionList<R: 'static> {
    pub section: Section,
    pub columns: &'static [Column<KeyOf<R>>],
    /// What is being waited for, such as "Loading room directory".
    pub activity: &'static str,
    /// Whether a row matches a search text in lower case.
    pub matches: fn(&R, &str) -> bool,
    /// Whether the answer may be used again for some time.
    pub is_cached: bool,
}

impl<R: Send + Sync + 'static> SectionList<R> {
    /// Checks the parameters and shows the list.
    pub(super) fn show<F>(
        self,
        context: PageContext,
        parameters: Result<Query<ListParameters>, QueryRejection>,
        fetch: impl FnOnce(Arc<App>, Arc<Login>) -> F,
        render: impl FnOnce(Rows<'_, R>, &Login) -> askama::Result<String> + Send + 'static,
    ) -> Response
    where
        F: Future<Output = Result<Answer<Vec<R>>, ApiError>> + Send + 'static,
    {
        let Some(login) = context.login().cloned() else {
            return login::required(&context);
        };
        let Ok(Query(mut parameters)) = parameters else {
            return invalid_parameters(&context);
        };
        if parameters.q.len() > MAX_SEARCH {
            let text = format!("The search text is longer than {MAX_SEARCH} bytes.");
            return WebError::InvalidInput(text).into_page(&context);
        }
        parameters.q = parameters.q.trim().to_owned();
        let search = parameters.q.to_lowercase();
        let path = link::section(self.section);
        let Some(list) = WholeList::new(self.columns, path, Vec::new(), parameters) else {
            return invalid_parameters(&context);
        };
        let info = PageInfo {
            title: vec![list.title(self.section.label())],
            section: Some(self.section),
            intro: String::new(),
        };
        let matches = self.matches;
        let render = move |rows: &Vec<R>| {
            let includes = |row: &R| search.is_empty() || matches(row, &search);
            render(list.rows(rows, includes), &login)
        };
        if self.is_cached {
            let key = format!("section {}", self.section.slug());
            data::show(context, &info, key, self.activity, fetch, render)
        } else {
            data::show_uncached(context, &info, self.activity, fetch, render)
        }
    }
}

/// Whether one of the texts contains `search`, which is in lower case.
pub(super) fn contains<'a>(texts: impl IntoIterator<Item = Option<&'a str>>, search: &str) -> bool {
    let mut texts = texts.into_iter().flatten();
    texts.any(|text| text.to_lowercase().contains(search))
}
