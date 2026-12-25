//! Login form, login and logout.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use askama::Template;
use axum::extract::rejection::{FormRejection, QueryRejection};
use axum::extract::{ConnectInfo, Form, Query};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use tower_sessions::Session;
use tracing::{debug, error, info, warn};

use super::App;

use super::address::local_or_start;
use super::error::{Problem, WebError};
use super::list::invalid_parameters;
use super::page::{self, PageContext, PageInfo};
use crate::auth::{self, LoginError};
use crate::tuwunel::Secret;
use crate::tuwunel::session::Provider;
use crate::view::format::seconds;
use crate::view::link;
use crate::view::{LoggedOut, LoginForm};

/// Longest accepted user name; Matrix IDs have at most 255 bytes.
const MAX_USER: usize = 255;

/// Where to go after login.
#[derive(Deserialize)]
pub(super) struct Target {
    #[serde(default)]
    return_to: String,
}

/// The submitted form. Either the token or the user and password are used.
#[derive(Deserialize)]
pub(super) struct Credentials {
    method: Method,
    #[serde(default)]
    user: String,
    password: Option<Secret>,
    token: Option<Secret>,
    #[serde(default)]
    return_to: String,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Method {
    Password,
    Token,
}

/// Shows the login form at its own address.
pub(super) async fn form(
    context: PageContext,
    target: Result<Query<Target>, QueryRejection>,
) -> Response {
    let Ok(Query(target)) = target else {
        return invalid_parameters(&context);
    };
    let return_to = local_or_start(&target.return_to).to_owned();
    if context.login().is_some() {
        return Redirect::to(&return_to).into_response();
    }
    show_form(&context, return_to)
}

/// Shows the login form in place of a page that needs a login. The address
/// stays the same, so the page appears there after login.
pub(super) fn required(context: &PageContext) -> Response {
    show_form(context, context.address().to_owned())
}

fn show_form(context: &PageContext, return_to: String) -> Response {
    let app = context.app().clone();
    page::streamed(
        context,
        &info("Log in"),
        "Asking the homeserver for login methods",
        async move {
            let attempted = "Asking for login methods";
            let methods = app.client.login_methods().await;
            let methods = methods.map_err(|error| Problem::from_api(attempted, &error))?;
            let sso = if methods.sso {
                single_sign_on(&methods.providers, &return_to)
            } else {
                Vec::new()
            };
            render(&LoginForm {
                password: methods.password,
                sso,
                user: "",
                return_to: &return_to,
            })
        },
    )
}

/// The ways to single sign-on: one per provider, or one that leaves the choice
/// to the homeserver.
fn single_sign_on(providers: &[Provider], return_to: &str) -> Vec<(String, String)> {
    let address = format!("/login/sso?return_to={}", link::encoded(return_to));
    if providers.is_empty() {
        return vec![(address, "Log in with single sign-on".to_owned())];
    }
    let choices = providers.iter().map(|provider| {
        let name = if provider.name.is_empty() {
            &provider.id
        } else {
            &provider.name
        };
        let address = format!("{address}&idp={}", link::encoded(&provider.id));
        (address, format!("Log in with {name}"))
    });
    choices.collect()
}

/// Logs in and goes to the page that was asked for.
pub(super) async fn submit(
    context: PageContext,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    form: Result<Form<Credentials>, FormRejection>,
) -> Response {
    // The text of a rejection could quote the input, so it is not shown.
    let Ok(Form(form)) = form else {
        return WebError::InvalidInput("The login form is incomplete.".to_owned())
            .into_page(&context);
    };
    let app = context.app();
    let address = client_address(peer.ip(), &headers);
    if let Err(wait) = app.login_limit.attempt(address) {
        warn!(%address, "login refused: too many attempts");
        let problem = too_many(wait);
        return refuse(&context, &form, StatusCode::TOO_MANY_REQUESTS, &problem);
    }

    let user = form.user.trim();
    let attempt = match (form.method, &form.password, &form.token) {
        (Method::Password, Some(password), _)
            if !user.is_empty() && user.len() <= MAX_USER && !password.is_empty() =>
        {
            Attempt::Password(user.to_owned(), password.clone())
        }
        (Method::Token, _, Some(token)) if !token.is_empty() => Attempt::Token(token.trimmed()),
        _ => {
            let problem = Problem {
                summary: "Login data missing".to_owned(),
                detail: "Enter a user name and password, or an access token.".to_owned(),
                advice: "Nothing was sent to the homeserver.".to_owned(),
                link: None,
            };
            return refuse(&context, &form, StatusCode::BAD_REQUEST, &problem);
        }
    };
    match log_in(app.clone(), context.session().clone(), address, attempt).await {
        Ok(()) => Redirect::to(local_or_start(&form.return_to)).into_response(),
        Err(Failed::Login(error)) => {
            warn!(%address, %error, "login failed");
            refuse(&context, &form, StatusCode::FORBIDDEN, &explain(&error))
        }
        Err(Failed::Session(error)) => {
            error!("{error:#}");
            WebError::Session.into_page(&context)
        }
    }
}

/// What a login is made with.
pub(super) enum Attempt {
    /// User name and password.
    Password(String, Secret),
    /// An access token that the user entered.
    Token(Secret),
    /// The token that single sign-on returned.
    LoginToken(Secret),
}

impl Attempt {
    /// Name of the method, for the log.
    fn method(&self) -> &'static str {
        match self {
            Self::Password(..) => "password",
            Self::Token(_) => "access token",
            Self::LoginToken(_) => "single sign-on",
        }
    }
}

/// Why a browser was not logged in.
pub(super) enum Failed {
    Login(LoginError),
    Session(anyhow::Error),
}

/// Logs in and binds the login to the browser, in place of the one it had.
///
/// This is a task of its own: the homeserver creates a token on the way, which
/// would be lost, and stay valid, if the browser left and the request was
/// dropped with it.
pub(super) async fn log_in(
    app: Arc<App>,
    session: Session,
    address: IpAddr,
    attempt: Attempt,
) -> Result<(), Failed> {
    let background = app.clone();
    let task = background.background.run(async move {
        let (client, revocations) = (&app.client, &app.revocations);
        let method = attempt.method();
        let login = match attempt {
            Attempt::Password(user, password) => {
                auth::with_password(client, revocations, &user, &password).await
            }
            Attempt::Token(token) => auth::with_token(client, token).await,
            Attempt::LoginToken(token) => auth::with_login_token(client, revocations, &token).await,
        };
        let login = Arc::new(login.map_err(Failed::Login)?);
        // A failure to revoke is logged and tried again, and does not affect
        // the new login.
        if let Some(previous) = app.sessions.end(&session).await {
            let _ = revocations.end(client, &previous).await;
        }
        let started = app.sessions.start(&session, login.clone()).await;
        if started.is_ok() {
            info!(user_id = login.user_id(), method, %address, "logged in");
        } else {
            let _ = revocations.end(client, &login).await;
        }
        started.map_err(Failed::Session)
    });
    task.await
        .unwrap_or_else(|error| Err(Failed::Session(error.into())))
}

/// Ends the login of this browser.
pub(super) async fn logout(context: PageContext) -> Response {
    let (app, session) = (context.app().clone(), context.session().clone());
    // A task of its own: once the login is forgotten here, the token must be
    // revoked, even if the browser leaves.
    let task = context.app().background.run(async move {
        let mut view = LoggedOut {
            kept_token: false,
            problem: None,
        };
        if let Some(login) = app.sessions.end(&session).await {
            info!(
                user_id = login.user_id(),
                revoke = login.is_own_token(),
                "logged out"
            );
            view.kept_token = !login.is_own_token();
            if let Err(error) = app.revocations.end(&app.client, &login).await {
                view.problem = Some(error.to_string());
            }
        }
        view
    });
    let html = match task.await {
        Ok(view) => render(&view),
        Err(error) => {
            error!(%error, "a logout did not finish");
            Err(Problem::internal())
        }
    };
    let html = html.unwrap_or_else(|problem| problem.to_html(context.time()));
    page::complete(
        &context.logged_out(),
        &info("Logged out"),
        StatusCode::OK,
        &html,
    )
}

/// Shows why a login failed, together with the form for another attempt.
fn refuse(
    context: &PageContext,
    form: &Credentials,
    status: StatusCode,
    problem: &Problem,
) -> Response {
    // Which methods are offered was known when the form was first shown.
    let form = LoginForm {
        password: matches!(form.method, Method::Password),
        sso: Vec::new(),
        user: &form.user,
        return_to: local_or_start(&form.return_to),
    };
    // The retry form lacks single sign-on, which only the login page asks for.
    let all = format!(
        "<p><a href=\"/login?return_to={}\">All ways to log in</a></p>",
        link::encoded(form.return_to)
    );
    let form = render(&form).unwrap_or_else(|problem| problem.to_html(context.time()));
    let html = problem.to_html(context.time()) + &form + &all;
    page::complete(context, &info("Login failed"), status, &html)
}

pub(super) fn too_many(wait: Duration) -> Problem {
    Problem {
        summary: "Too many login attempts".to_owned(),
        detail: format!("The next attempt is possible in {}.", seconds(wait)),
        advice: "Wait, then try again. Existing logins are not affected.".to_owned(),
        link: None,
    }
}

/// Shows why a login that did not come from the form failed, with a link to it.
pub(super) fn refused(context: &PageContext, status: StatusCode, problem: &Problem) -> Response {
    let link = "<p><a href=\"/login\">Back to the login page</a></p>";
    let html = problem.to_html(context.time()) + link;
    page::complete(context, &info("Login failed"), status, &html)
}

pub(super) fn explain(error: &LoginError) -> Problem {
    match error {
        LoginError::NotAdmin => Problem {
            summary: "Not an administrator".to_owned(),
            detail: "The login is valid, but this user does not administrate the homeserver. \
                     No login was kept."
                .to_owned(),
            advice: "Log in as a user who is a member of the server's admin room.".to_owned(),
            link: None,
        },
        LoginError::Api(error) => Problem::from_api("Logging in", error),
    }
}

fn info(title: &str) -> PageInfo {
    PageInfo {
        title: vec![title.to_owned()],
        section: None,
        intro: String::new(),
    }
}

fn render(template: &impl Template) -> Result<String, Problem> {
    template.render().map_err(|error| {
        error!(%error, "cannot render a page");
        Problem::internal()
    })
}

/// Address of the browser. The reverse proxy appends it to `X-Forwarded-For`;
/// earlier entries, and the header as a whole if the connection does not come
/// from this machine, could be forged.
pub(super) fn client_address(peer: IpAddr, headers: &HeaderMap) -> IpAddr {
    let forwarded = headers
        .get_all("x-forwarded-for")
        .iter()
        .next_back()
        .and_then(|value| value.to_str().ok()?.rsplit(',').next()?.trim().parse().ok())
        .filter(|_| peer.to_canonical().is_loopback());
    let (address, source) = match forwarded {
        Some(address) => (address, "X-Forwarded-For"),
        None => (peer, "connection"),
    };
    debug!(%address, source, "address of the browser");
    address
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    #[test]
    fn forwarded_address_is_trusted_only_from_this_machine() {
        let local = IpAddr::from([127, 0, 0, 1]);
        let remote = IpAddr::from([192, 0, 2, 1]);
        for (peer, header, expected) in [
            (local, Some("198.51.100.7"), "198.51.100.7"),
            (local, Some("203.0.113.9, 198.51.100.7"), "198.51.100.7"),
            (local, Some("nonsense"), "127.0.0.1"),
            (local, None, "127.0.0.1"),
            (remote, Some("198.51.100.7"), "192.0.2.1"),
        ] {
            let mut headers = HeaderMap::new();
            if let Some(header) = header {
                headers.insert("x-forwarded-for", HeaderValue::from_static(header));
            }
            assert_eq!(client_address(peer, &headers).to_string(), expected);
        }
    }
}
