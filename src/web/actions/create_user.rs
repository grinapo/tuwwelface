//! Creating an account.

use askama::Template;
use axum::http::StatusCode;
use axum::response::Response;

use super::super::error::WebError;
use super::super::login;
use super::super::page::{self, PageContext, PageInfo};
use super::{Done, Failure, Submitted, Values, checked, perform};
use crate::tuwunel::Secret;
use crate::tuwunel::id::UserId;
use crate::tuwunel::user_actions::AccountChange;
use crate::view::actions::{Field, Form, Forms};
use crate::view::{Section, link};

/// Address of the form.
pub(in crate::web) const ADDRESS: &str = "/users/new";
/// Longest accepted display name, in bytes.
const MAX_NAME: usize = 1000;

fn info() -> PageInfo {
    PageInfo {
        title: vec!["New user".to_owned(), Section::Users.label().to_owned()],
        section: Some(Section::Users),
        intro: String::new(),
    }
}

/// The form for a new account.
pub(in crate::web) async fn form(context: PageContext) -> Response {
    let Some(login) = context.login() else {
        return login::required(&context);
    };
    let server = login.server();
    let forms = [Form {
        heading: format!("Create a user on {server}"),
        address: ADDRESS.to_owned(),
        effects: vec![
            "The name may contain a to z, digits and . _ = - / +. It cannot be changed later."
                .to_owned(),
        ],
        fields: vec![
            Field::text("name", "User name", "").required(),
            Field::text("displayname", "Display name", ""),
            Field::password("password", "Password").required(),
            Field::password("repeated", "Repeat the password").required(),
            Field::check("admin", "Administrator of the server", false),
        ],
        button: "Create user",
        ticket: login.tickets().issue(),
        ..Form::default()
    }];
    let page = Forms {
        back: ("/users", "Users"),
        forms: &forms,
    };
    match page.render() {
        Ok(html) => page::complete(&context, &info(), StatusCode::OK, &html),
        Err(error) => WebError::from(error).into_page(&context),
    }
}

/// A new account as asked for by the form.
struct NewUser {
    id: UserId,
    change: AccountChange,
}

fn check(values: &Values, server: &str) -> Result<NewUser, String> {
    let name = values.get("name").trim();
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "._=-/+".contains(c);
    if name.is_empty() || !name.chars().all(allowed) {
        return Err("The user name is empty or has characters that are not allowed.".to_owned());
    }
    let id = UserId::parse(&format!("@{name}:{server}")).ok_or("The user name is too long.")?;
    let password = values.get("password");
    if password.is_empty() || password != values.get("repeated") {
        return Err("The password is empty, or the two passwords differ.".to_owned());
    }
    let displayname = values.get("displayname").trim();
    if displayname.len() > MAX_NAME {
        return Err(format!("The display name is longer than {MAX_NAME} bytes."));
    }
    let change = AccountChange {
        displayname: (!displayname.is_empty()).then(|| displayname.to_owned()),
        password: Some(Secret::from(password.to_owned())),
        admin: values.is_checked("admin").then_some(true),
        ..AccountChange::default()
    };
    Ok(NewUser { id, change })
}

/// Creates the account, unless there already is one with this name.
pub(in crate::web) async fn submit(context: PageContext, form: Submitted) -> Response {
    let checked = checked(&context, form, |values, login| {
        check(values, login.server())
    });
    let (values, user) = match checked {
        Ok(checked) => checked,
        Err(response) => return *response,
    };
    let admin = if user.change.admin == Some(true) {
        " as administrator"
    } else {
        ""
    };
    let what = format!("Create user {}{admin}", user.id);
    let back = ("/users".to_owned(), "Users".to_owned());
    let ticket = values.get("ticket");
    perform(
        context,
        &info(),
        what,
        back,
        ticket,
        |app, login| async move {
            let (client, token) = (&app.client, login.token());
            // The request that creates an account also changes an existing one.
            match client.user(token, &user.id).await {
                Ok(_) => return Err(Failure::Refused("This user already exists.".to_owned())),
                Err(error) if error.has_code("M_NOT_FOUND") => {}
                Err(error) => return Err(Failure::Unchanged(error)),
            }
            client.put_account(token, &user.id, &user.change).await?;
            let page = (
                link::user(user.id.as_str()),
                format!("Account of {}", user.id),
            );
            Ok(Done {
                remark: String::new(),
                links: vec![page],
            })
        },
    )
}
