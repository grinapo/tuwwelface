//! User list.

use askama::Template;
use axum::extract::Query;
use axum::extract::rejection::QueryRejection;
use axum::response::Response;
use serde::Deserialize;

use super::data;
use super::filtered_list::{Filter, FilteredParameters};
use super::list::{PER_PAGE, invalid_parameters, offset};
use super::page::PageContext;
use crate::tuwunel::NO_LIMIT;
use crate::tuwunel::user::{UserEntry, UserList, UserQuery};
use crate::view::Section;
use crate::view::table::{KeyOf, Table};
use crate::view::users as view;

/// Which users to list.
#[derive(Clone, Copy, Default, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Show {
    #[default]
    All,
    Admins,
    Active,
    Deactivated,
}

impl Filter for Show {
    const ALL: &'static [Self] = &[Self::All, Self::Admins, Self::Active, Self::Deactivated];

    /// Name in addresses and label.
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::All => ("all", "All users"),
            Self::Admins => ("admins", "Administrators"),
            Self::Active => ("active", "Active users"),
            Self::Deactivated => ("deactivated", "Deactivated users"),
        }
    }
}

type ListTable = Table<Option<KeyOf<UserEntry>>>;

/// Parameters of the user list.
pub(super) type ListParameters = FilteredParameters<Show>;

impl ListParameters {
    /// What to ask for. Where the homeserver cannot sort, this is the complete
    /// list: sorting single pages would be misleading.
    fn query(&self, table: &ListTable) -> UserQuery {
        let sorts_here = own_key(table).is_some();
        UserQuery {
            search: self.q.clone(),
            admins: (self.show == Show::Admins).then_some(true),
            deactivated: match self.show {
                Show::All | Show::Admins => None,
                Show::Active => Some(false),
                Show::Deactivated => Some(true),
            },
            descending: !sorts_here && table.sort.is_some_and(|sort| sort.descending),
            from: if sorts_here { 0 } else { offset(self.page()) },
            limit: if sorts_here {
                NO_LIMIT
            } else {
                PER_PAGE.into()
            },
        }
    }

    fn render(&self, table: &ListTable, users: &UserList) -> askama::Result<String> {
        let rows = self.rows(&users.users, own_key(table));
        view::List {
            search: &self.q,
            show: &self.choices(),
            sort: &self.sort,
            headers: &table.headers,
            pager: self.pager(Section::Users, rows.len(), users.total),
            users: rows,
        }
        .render()
    }
}

/// Key and direction, if the list is sorted here and not by the homeserver.
fn own_key(table: &ListTable) -> Option<(KeyOf<UserEntry>, bool)> {
    let sort = table.sort?;
    Some((sort.column.by?, sort.descending))
}

/// The user list.
pub(super) async fn list(
    context: PageContext,
    parameters: Result<Query<ListParameters>, QueryRejection>,
) -> Response {
    let parameters = match ListParameters::checked(&context, parameters) {
        Ok(parameters) => parameters,
        Err(response) => return *response,
    };
    let address = |sort: &str| parameters.address(Section::Users, sort, 1);
    let Some(table) = Table::new(view::LIST, &parameters.sort, address) else {
        return invalid_parameters(&context);
    };
    let query = parameters.query(&table);
    let activity = match own_key(&table) {
        Some(_) => "Loading all users to sort them",
        None => "Loading user list",
    };
    data::show(
        context,
        &parameters.info(Section::Users, &table.title()),
        format!("users {query:?}"),
        activity,
        |app, login| async move { app.client.users(login.token(), &query).await },
        move |list: &UserList| parameters.render(&table, list),
    )
}
