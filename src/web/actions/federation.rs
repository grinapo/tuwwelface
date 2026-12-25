//! Changes to the connections to other servers.

use axum::extract::Path;
use axum::extract::rejection::PathRejection;
use axum::response::Response;

use super::super::error::WebError;
use super::super::login;
use super::super::page::PageContext;
use super::{Done, Submitted, ask, checked, perform, section_info};
use crate::tuwunel::id::ServerName;
use crate::view::actions::Form;
use crate::view::{Section, link};

fn server_of(
    context: &PageContext,
    path: Result<Path<String>, PathRejection>,
) -> Result<ServerName, Box<Response>> {
    let Some(login) = context.login() else {
        return Err(Box::new(login::required(context)));
    };
    let server = path.ok().and_then(|Path(name)| ServerName::parse(&name));
    match server {
        Some(server) if server.as_str() != login.server() => Ok(server),
        _ => Err(Box::new(WebError::NotFound.into_page(context))),
    }
}

fn server_page(server: &ServerName) -> (String, String) {
    (link::server(server.as_str()), format!("Server {server}"))
}

/// The form for trying to reach a server again.
pub(in crate::web) async fn reset(
    context: PageContext,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    let server = match server_of(&context, path) {
        Ok(server) => server,
        Err(response) => return *response,
    };
    let back = server_page(&server);
    let activity = format!("Loading state of {server}");
    let info = section_info("Reset connection", Section::Federation);
    ask(context, &info, back, &activity, |app, login| async move {
        app.client.destination(login.token(), &server).await?;
        Ok(vec![Form {
            heading: format!("Reset connection: {server}"),
            address: format!("{}/reset", link::server(server.as_str())),
            effects: vec![
                "The pause after failures ends, and the server is tried again at once.".to_owned(),
            ],
            button: "Reset connection",
            ..Form::default()
        }])
    })
}

/// Tries to reach a server again.
pub(in crate::web) async fn submit_reset(
    context: PageContext,
    path: Result<Path<String>, PathRejection>,
    form: Submitted,
) -> Response {
    let server = match server_of(&context, path) {
        Ok(server) => server,
        Err(response) => return *response,
    };
    let (values, ()) = match checked(&context, form, |_, _| Ok(())) {
        Ok(checked) => checked,
        Err(response) => return *response,
    };
    let what = format!("Reset connection to {server}");
    let back = server_page(&server);
    let info = section_info("Reset connection", Section::Federation);
    let ticket = values.get("ticket");
    perform(
        context,
        &info,
        what,
        back,
        ticket,
        |app, login| async move {
            app.client.reset_connection(login.token(), &server).await?;
            Ok(Done::default())
        },
    )
}
