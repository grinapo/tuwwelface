//! What the user list and the room list share: a search text, a choice of which
//! entries, an order and a page. Unless the order is one the homeserver cannot
//! give, it does all of that itself.

use std::num::NonZeroU32;

use axum::extract::Query;
use axum::extract::rejection::QueryRejection;
use axum::response::Response;
use serde::Deserialize;

use super::error::WebError;
use super::list::{self, MAX_SEARCH, PER_PAGE, invalid_parameters, with_page, with_position};
use super::login;
use super::page::{PageContext, PageInfo};
use crate::view::pager::Pager;
use crate::view::table::{KeyOf, sorted};
use crate::view::{Choice, Section, link};

/// The choices of which entries to list.
pub(super) trait Filter: Copy + Default + PartialEq + 'static {
    /// All of them, in the order in which they are offered. The default, which
    /// lists everything, is left out of addresses.
    const ALL: &'static [Self];

    /// Name in addresses and label.
    fn names(self) -> (&'static str, &'static str);
}

/// Parameters of such a list.
#[derive(Clone, Deserialize)]
pub(super) struct FilteredParameters<S> {
    #[serde(default)]
    pub q: String,
    #[serde(default)]
    pub show: S,
    #[serde(default)]
    pub sort: String,
    page: Option<NonZeroU32>,
}

impl<S: Filter> FilteredParameters<S> {
    /// The parameters of a logged in browser, checked. Otherwise the page that
    /// says why not.
    pub(super) fn checked(
        context: &PageContext,
        parameters: Result<Query<Self>, QueryRejection>,
    ) -> Result<Self, Box<Response>> {
        if context.login().is_none() {
            return Err(Box::new(login::required(context)));
        }
        let mut parameters = match parameters {
            Ok(Query(parameters)) if parameters.q.len() <= MAX_SEARCH => parameters,
            Ok(_) => {
                let text = format!("The search text is longer than {MAX_SEARCH} bytes.");
                return Err(Box::new(WebError::InvalidInput(text).into_page(context)));
            }
            Err(_) => return Err(Box::new(invalid_parameters(context))),
        };
        parameters.q = parameters.q.trim().to_owned();
        Ok(parameters)
    }

    pub(super) fn page(&self) -> u32 {
        list::number(self.page)
    }

    /// Title and menu of the page. `order` is what the table adds to the title.
    pub(super) fn info(&self, section: Section, order: &str) -> PageInfo {
        let mut title = if self.show == S::default() {
            section.label().to_owned()
        } else {
            self.show.names().1.to_owned()
        };
        if !self.q.is_empty() {
            title += &format!(" matching \"{}\"", self.q);
        }
        PageInfo {
            title: vec![with_page(title + order, self.page())],
            section: Some(section),
            intro: String::new(),
        }
    }

    /// Address of another order or page of the same list.
    pub(super) fn address(&self, section: Section, sort: &str, page: u32) -> String {
        let mut parameters = Vec::new();
        if !self.q.is_empty() {
            parameters.push(("q", self.q.as_str()));
        }
        if self.show != S::default() {
            parameters.push(("show", self.show.names().0));
        }
        with_position(&link::section(section), parameters, sort, page)
    }

    /// The choices with name, label and whether it is the current one.
    pub(super) fn choices(&self) -> Vec<Choice> {
        let choices = S::ALL.iter().map(|&show| {
            let (name, label) = show.names();
            (name, label, show == self.show)
        });
        choices.collect()
    }

    /// The rows of this page. `own_key` is given if the answer is the complete
    /// list, to be sorted here; otherwise the homeserver has done all of it.
    pub(super) fn rows<'a, R>(
        &self,
        answer: &'a [R],
        own_key: Option<(KeyOf<R>, bool)>,
    ) -> Vec<&'a R> {
        match own_key {
            Some((key, descending)) => list::part(sorted(answer, key, descending), self.page()),
            None => answer.iter().collect(),
        }
    }

    /// Links to other pages of the list, which has `total` rows.
    pub(super) fn pager(&self, section: Section, shown: usize, total: u64) -> Pager {
        Pager::new(self.page(), PER_PAGE, shown, total, |page| {
            self.address(section, &self.sort, page)
        })
    }
}
