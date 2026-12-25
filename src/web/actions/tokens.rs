//! Changes to registration tokens.
//!
//! A registration token is a secret. It is never part of an address of this
//! program, of a title, of the list of running operations or of a log.

use axum::response::Response;

use super::super::login;
use super::super::page::{self, PageContext};
use super::{Done, Failure, Submitted, Values, ask, checked, perform, section_info, show};
use crate::auth::sessions::Login;
use crate::tuwunel::registration::{MAX_TOKEN, RegistrationTokenId};
use crate::tuwunel::server_actions::NewToken;
use crate::view::Section;
use crate::view::actions::{Field, Form};
use crate::view::format::{moment, visible};

fn tokens_back() -> (String, String) {
    ("/tokens".to_owned(), "Registration tokens".to_owned())
}

/// The day of a time, as a date field takes it.
fn day(milliseconds: Option<u64>) -> String {
    let text = moment(&milliseconds, "");
    text.split(' ').next().unwrap_or_default().to_owned()
}

fn limit_fields(uses: Option<u64>, expiry: Option<u64>) -> [Field; 2] {
    let uses = uses.map_or_else(String::new, |uses| uses.to_string());
    let mut date = Field::date(
        "expiry",
        "Valid until the start of this day (UTC), empty: no limit",
    );
    date.value = day(expiry);
    [
        Field::number("uses_allowed", "Allowed uses, empty: no limit", uses),
        date,
    ]
}

/// The form for a new token.
pub(in crate::web) async fn new_token(context: PageContext) -> Response {
    if context.login().is_none() {
        return login::required(&context);
    }
    let mut fields = vec![
        Field::text("token", "Token, empty: invented by the server", ""),
        Field::number("length", "Length of an invented token", ""),
    ];
    fields.extend(limit_fields(Some(1), None));
    let form = Form {
        heading: "Create a registration token".to_owned(),
        address: "/tokens/new".to_owned(),
        effects: vec!["Whoever knows the token can register an account with it.".to_owned()],
        fields,
        button: "Create token",
        ..Form::default()
    };
    let info = section_info("New token", Section::Tokens);
    show(&context, &info, ("/tokens", "Registration tokens"), form)
}

/// A token as it can be addressed.
fn token_id(text: &str) -> Result<RegistrationTokenId, String> {
    RegistrationTokenId::new(text).ok_or_else(|| {
        format!("A token has at most {MAX_TOKEN} of the characters A to Z, a to z, 0 to 9, . _ ~ -")
    })
}

fn check_new_token(values: &Values) -> Result<NewToken, String> {
    let token = values.get("token").trim();
    let token = if token.is_empty() {
        None
    } else {
        Some(token_id(token)?)
    };
    let length = values.number("length")?;
    if length.is_some_and(|length| length == 0 || length > MAX_TOKEN as u64) {
        return Err(format!("The length is 1 to {MAX_TOKEN}."));
    }
    Ok(NewToken {
        token,
        length,
        uses_allowed: values.number("uses_allowed")?,
        expiry_time: values.date("expiry")?,
    })
}

/// Creates a token.
pub(in crate::web) async fn submit_new_token(context: PageContext, form: Submitted) -> Response {
    let checked = checked(&context, form, |values, _| check_new_token(values));
    let (values, new) = match checked {
        Ok(checked) => checked,
        Err(response) => return *response,
    };
    let what = "Create a registration token".to_owned();
    let info = section_info("New token", Section::Tokens);
    perform(
        context,
        &info,
        what,
        tokens_back(),
        values.get("ticket"),
        |app, login| async move {
            let result = app.client.create_token(login.token(), &new).await;
            result.map_err(|error| error.without_message())?;
            Ok(Done {
                remark: "It is in the list of tokens.".to_owned(),
                ..Done::default()
            })
        },
    )
}

/// Shows the forms to change or delete one token. It is a POST, so that the
/// token is not part of the address; nothing is changed by it.
pub(in crate::web) async fn change_token(context: PageContext, form: Submitted) -> Response {
    let chosen = |values: &Values, _: &Login| Ok(values.get("token").to_owned());
    let token = match checked(&context, form, chosen) {
        Ok((_, token)) => token,
        Err(response) => return *response,
    };
    let info = section_info("Change token", Section::Tokens);
    let activity = "Loading registration tokens";
    page::not_stored(ask(
        context,
        &info,
        tokens_back(),
        activity,
        |app, login| async move {
            let tokens = app.client.registration_tokens(login.token()).await?.value;
            let Some(found) = tokens.into_iter().find(|entry| entry.token == token) else {
                let text = "There is no such token any more.".to_owned();
                return Err(Failure::Refused(text));
            };
            let shown = visible(&found.token);
            let hidden = || Field::hidden("token", token.clone());
            let mut fields = vec![
                hidden(),
                Field::hidden("old_expiry", day(found.expiry_time)),
                Field::hidden(
                    "old_expiry_time",
                    found
                        .expiry_time
                        .map_or_else(String::new, |t| t.to_string()),
                ),
            ];
            fields.extend(limit_fields(found.uses_allowed, found.expiry_time));
            let edit = Form {
                heading: format!("Change limits of token {shown}"),
                address: "/tokens/update".to_owned(),
                fields,
                button: "Change limits",
                ..Form::default()
            };
            let delete = Form {
                heading: format!("Delete token {shown}"),
                address: "/tokens/delete".to_owned(),
                effects: vec!["Nobody can register with it any more.".to_owned()],
                fields: vec![hidden()],
                button: "Delete token",
                ..Form::default()
            };
            Ok(vec![edit, delete])
        },
    ))
}

/// Changes the limits of a token.
pub(in crate::web) async fn update_token(context: PageContext, form: Submitted) -> Response {
    let checked = checked(&context, form, |values, _| {
        // A date field has no time of day, so an unchanged one keeps the exact
        // time that the token has.
        let expiry = if values.get("expiry") == values.get("old_expiry") {
            values.number("old_expiry_time")?
        } else {
            values.date("expiry")?
        };
        let token = token_id(values.get("token"))?;
        Ok((token, values.number("uses_allowed")?, expiry))
    });
    let (values, (token, uses, expiry)) = match checked {
        Ok(checked) => checked,
        Err(response) => return *response,
    };
    let what = "Change the limits of a registration token".to_owned();
    let info = section_info("Change token", Section::Tokens);
    perform(
        context,
        &info,
        what,
        tokens_back(),
        values.get("ticket"),
        |app, login| async move {
            let client = &app.client;
            let result = client
                .update_token(login.token(), &token, uses, expiry)
                .await;
            result.map_err(|error| error.without_message())?;
            Ok(Done::default())
        },
    )
}

/// Deletes a token.
pub(in crate::web) async fn delete_token(context: PageContext, form: Submitted) -> Response {
    let checked = checked(&context, form, |values, _| token_id(values.get("token")));
    let (values, token) = match checked {
        Ok(checked) => checked,
        Err(response) => return *response,
    };
    let what = "Delete a registration token".to_owned();
    let info = section_info("Delete token", Section::Tokens);
    perform(
        context,
        &info,
        what,
        tokens_back(),
        values.get("ticket"),
        |app, login| async move {
            let result = app.client.delete_token(login.token(), &token).await;
            result.map_err(|error| error.without_message())?;
            Ok(Done::default())
        },
    )
}
