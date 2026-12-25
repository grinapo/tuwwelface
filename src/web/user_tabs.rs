//! The pages of one user.

use std::collections::BTreeMap;
use std::future::Future;
use std::num::NonZeroU32;
use std::sync::Arc;

use askama::Template;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Path, Query};
use axum::response::Response;
use serde::Deserialize;

use super::actions::users as actions;
use super::error::WebError;
use super::list::{self, PER_PAGE, invalid_parameters, offset, with_page, with_position};
use super::login;
use super::page::{PageContext, PageInfo};
use super::room_list::with_names;
use super::{App, data};
use crate::auth::sessions::Login;
use crate::tuwunel::id::UserId;
use crate::tuwunel::user::{AccountData, MediaList, MediaQuery, UserDetails};
use crate::tuwunel::{Answer, ApiError};
use crate::view::Section;
use crate::view::actions::Menu;
use crate::view::pager::Pager;
use crate::view::room_names::{ROOMS, WithNames, joined_rows};
use crate::view::table::{Column, KeyOf, Table};
use crate::view::users::{self as view, UserTab};

/// Parameters of a user's pages. Not every page uses them.
#[derive(Clone, Default, Deserialize)]
pub(super) struct TabParameters {
    #[serde(default)]
    sort: String,
    page: Option<NonZeroU32>,
}

impl TabParameters {
    fn page(&self) -> u32 {
        list::number(self.page)
    }
}

/// The main page of a user.
pub(super) async fn account(
    context: PageContext,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    match path {
        Ok(Path(id)) => show_tab(context, &id, UserTab::Account, TabParameters::default()),
        Err(_) => WebError::NotFound.into_page(&context),
    }
}

/// The other pages of a user.
pub(super) async fn tab(
    context: PageContext,
    path: Result<Path<(String, String)>, PathRejection>,
    parameters: Result<Query<TabParameters>, QueryRejection>,
) -> Response {
    let Ok(Path((id, slug))) = path else {
        return WebError::NotFound.into_page(&context);
    };
    let Some(tab) = UserTab::from_slug(&slug) else {
        return WebError::NotFound.into_page(&context);
    };
    match parameters {
        Ok(Query(parameters)) => show_tab(context, &id, tab, parameters),
        Err(_) if context.login().is_none() => login::required(&context),
        Err(_) => invalid_parameters(&context),
    }
}

/// A page of a user that is made from one answer.
struct TabPage {
    context: PageContext,
    user: UserId,
    tab: UserTab,
    parameters: TabParameters,
    /// Display name, if the account was loaded recently.
    name: Option<String>,
    intro: String,
}

/// Key of the account of a user in the cache.
fn details_key(user: &UserId) -> String {
    format!("user {user}")
}

impl TabPage {
    fn key(&self) -> String {
        format!("{} {}", self.tab.slug(), self.user)
    }

    /// What is waited for. `what` names the data of the page.
    fn activity(&self, what: &str) -> String {
        format!("Loading {what} of {}", self.user)
    }

    fn path(&self) -> String {
        self.tab.address(self.user.as_str())
    }

    /// Title and menu. `order` is what a table adds to the title, and `page`
    /// the number of a part of a long list.
    fn info(&self, order: &str, page: u32) -> PageInfo {
        let id = self.user.as_str();
        let name = self.name.as_deref();
        PageInfo {
            title: vec![
                with_page(format!("{}{order}", self.tab.label()), page),
                name.map_or_else(|| id.to_owned(), |name| format!("{name} ({id})")),
                Section::Users.label().to_owned(),
            ],
            section: Some(Section::Users),
            intro: self.intro.clone(),
        }
    }

    fn show<T, F>(
        self,
        info: PageInfo,
        key: String,
        activity: String,
        fetch: impl FnOnce(Arc<App>, Arc<Login>, UserId) -> F,
        render: impl FnOnce(&T) -> askama::Result<String> + Send + 'static,
    ) -> Response
    where
        T: Send + Sync + 'static,
        F: Future<Output = Result<Answer<T>, ApiError>> + Send + 'static,
    {
        let user = self.user;
        let fetch = |app, login| fetch(app, login, user);
        data::show(self.context, &info, key, &activity, fetch, render)
    }

    /// Like [`Self::show`], for a page with a table that is sorted here.
    fn show_table<R, T, F>(
        self,
        columns: &'static [Column<KeyOf<R>>],
        key: String,
        activity: String,
        fetch: impl FnOnce(Arc<App>, Arc<Login>, UserId) -> F,
        render: impl FnOnce(&T, &Table<KeyOf<R>>) -> askama::Result<String> + Send + 'static,
    ) -> Response
    where
        R: 'static,
        T: Send + Sync + 'static,
        F: Future<Output = Result<Answer<T>, ApiError>> + Send + 'static,
    {
        let path = self.path();
        let address = |sort: &str| with_position(&path, Vec::new(), sort, 1);
        let Some(table) = Table::new(columns, &self.parameters.sort, address) else {
            return invalid_parameters(&self.context);
        };
        let info = self.info(&table.title(), 1);
        self.show(info, key, activity, fetch, move |value| {
            render(value, &table)
        })
    }

    fn show_media(self) -> Response {
        let path = self.path();
        let sort = self.parameters.sort.clone();
        let address = |sort: &str| with_position(&path, Vec::new(), sort, 1);
        let Some(table) = Table::new(view::MEDIA, &sort, address) else {
            return invalid_parameters(&self.context);
        };
        let page = self.parameters.page();
        let query = MediaQuery {
            sort: table.sort.map(|sort| (sort.column.by, sort.descending)),
            from: offset(page),
            limit: PER_PAGE.into(),
        };
        let info = self.info(&table.title(), page);
        let key = format!("{} {query:?}", self.key());
        let activity = self.activity("media");
        let server = self.user.server().to_owned();
        self.show(
            info,
            key,
            activity,
            move |app, login, id| async move {
                app.client.user_media(login.token(), &id, query).await
            },
            move |list: &MediaList| {
                let shown = list.media.len();
                view::Media {
                    server: &server,
                    headers: &table.headers,
                    media: &list.media,
                    pager: Pager::new(page, PER_PAGE, shown, list.total, |page| {
                        with_position(&path, Vec::new(), &sort, page)
                    }),
                }
                .render()
            },
        )
    }

    fn show_actions(self) -> Response {
        let own_id = self
            .context
            .login()
            .map_or_else(String::new, |login| login.user_id().to_owned());
        let info = self.info("", 1);
        let activity = self.activity("account");
        let (user, id) = (self.user.clone(), self.user);
        data::show_uncached(
            self.context,
            &info,
            &activity,
            |app, login| async move { app.client.user(login.token(), &id).await },
            move |details: &UserDetails| {
                let choices = actions::choices(details, user.as_str(), &own_id);
                Menu { choices: &choices }.render()
            },
        )
    }
}

fn show_tab(context: PageContext, id: &str, tab: UserTab, parameters: TabParameters) -> Response {
    let Some(login) = context.login() else {
        return login::required(&context);
    };
    let Some(user) = UserId::parse(id) else {
        let text = "This is not a user ID of the form @name:server.";
        return WebError::InvalidInput(text.to_owned()).into_page(&context);
    };
    let details = login.cache().get::<UserDetails>(&details_key(&user));
    let name = details
        .as_ref()
        .and_then(|details| details.value.displayname.as_deref())
        .filter(|name| !name.trim().is_empty())
        .map(str::to_owned);
    let intro = view::Intro {
        id,
        name: name.as_deref(),
        current: tab,
    };
    let intro = match intro.render() {
        Ok(intro) => intro,
        Err(error) => return WebError::from(error).into_page(&context),
    };
    let page = TabPage {
        context,
        user,
        tab,
        parameters,
        name,
        intro,
    };
    match tab {
        UserTab::Account => {
            let (info, key) = (page.info("", 1), details_key(&page.user));
            let activity = page.activity("account");
            page.show(
                info,
                key,
                activity,
                |app, login, id| async move { app.client.user(login.token(), &id).await },
                |user: &UserDetails| view::Account { user }.render(),
            )
        }
        UserTab::Identity => {
            let (key, activity) = (details_key(&page.user), page.activity("account"));
            page.show_table(
                view::IDENTITY,
                key,
                activity,
                |app, login, id| async move { app.client.user(login.token(), &id).await },
                |user: &UserDetails, table| {
                    view::Identity {
                        ids: table.sorted(&user.threepids),
                        headers: &table.headers,
                    }
                    .render()
                },
            )
        }
        UserTab::Connections => {
            let (key, activity) = (page.key(), page.activity("connections"));
            page.show_table(
                view::CONNECTIONS,
                key,
                activity,
                |app, login, id| async move { app.client.connections(login.token(), &id).await },
                |rows: &Vec<_>, table| {
                    view::Connections {
                        connections: table.sorted(rows),
                        headers: &table.headers,
                    }
                    .render()
                },
            )
        }
        UserTab::Devices => {
            let actions = UserTab::Actions.address(page.user.as_str());
            let delete = format!("{actions}/delete-devices/choose");
            let (key, activity) = (page.key(), page.activity("devices"));
            page.show_table(
                view::DEVICES,
                key,
                activity,
                |app, login, id| async move { app.client.devices(login.token(), &id).await },
                move |rows: &Vec<_>, table| {
                    view::Devices {
                        delete: &delete,
                        devices: table.sorted(rows),
                        headers: &table.headers,
                    }
                    .render()
                },
            )
        }
        UserTab::Rooms => {
            let key = page.key();
            let activity = format!("{} and the names of all rooms", page.activity("rooms"));
            page.show_table(
                ROOMS,
                key,
                activity,
                |app, login, id| async move {
                    let rooms = app.client.joined_rooms(login.token(), &id);
                    with_names(&app, &login, rooms).await
                },
                |rooms: &WithNames<Vec<_>>, table| {
                    view::Rooms {
                        headers: &table.headers,
                        rooms: table.sorted(&joined_rows(rooms)),
                        shows_membership: false,
                        names_problem: rooms.problem(),
                    }
                    .render()
                },
            )
        }
        UserTab::Memberships => {
            let key = page.key();
            let activity = format!(
                "{} and the names of all rooms",
                page.activity("memberships")
            );
            page.show_table(
                view::MEMBERSHIPS,
                key,
                activity,
                |app, login, id| async move {
                    let rooms = app.client.memberships(login.token(), &id);
                    with_names(&app, &login, rooms).await
                },
                |rooms: &WithNames<BTreeMap<_, _>>, table| {
                    view::Rooms {
                        headers: &table.headers,
                        rooms: table.sorted(&view::membership_rows(rooms)),
                        shows_membership: true,
                        names_problem: rooms.problem(),
                    }
                    .render()
                },
            )
        }
        UserTab::Media => page.show_media(),
        UserTab::Pushers => {
            let (key, activity) = (page.key(), page.activity("pushers"));
            page.show_table(
                view::PUSHERS,
                key,
                activity,
                |app, login, id| async move { app.client.pushers(login.token(), &id).await },
                |rows: &Vec<_>, table| {
                    view::Pushers {
                        pushers: table.sorted(rows),
                        headers: &table.headers,
                    }
                    .render()
                },
            )
        }
        UserTab::AccountData => {
            let (info, key) = (page.info("", 1), page.key());
            let activity = page.activity("account data");
            page.show(
                info,
                key,
                activity,
                |app, login, id| async move { app.client.account_data(login.token(), &id).await },
                |data: &AccountData| view::AccountDataView { data }.render(),
            )
        }
        UserTab::Actions => page.show_actions(),
    }
}
