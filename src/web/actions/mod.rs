//! What every change has in common.
//!
//! A change takes two requests. The first one reads the target anew and shows a
//! form that names it and the effect; it changes nothing. The second one, a
//! POST from that form, carries the change out. It runs to its end even if the
//! browser goes away, and its result is kept for the login.

pub(super) mod create_user;
pub(super) mod federation;
pub(super) mod media;
pub(super) mod media_cleanup;
mod room_media;
pub(super) mod rooms;
pub(super) mod tokens;
pub(super) mod user_submit;
pub(super) mod users;

use std::future::Future;
use std::sync::Arc;

use askama::Template;
use axum::extract::Form;
use axum::extract::rejection::FormRejection;
use axum::http::StatusCode;
use axum::response::Response;
use time::{Date, Month, OffsetDateTime};
use tracing::{error, info, warn};
use zeroize::Zeroize;

use super::App;
use super::error::{Problem, WebError};
use super::login;
use super::page::{self, PageContext, PageInfo};
use crate::auth::sessions::Login;
use crate::notices::Notice;
use crate::tuwunel::{ApiError, Secret};
use crate::view::Section;
use crate::view::actions as view;
use crate::view::format::visible;

/// The texts that name an action.
pub(super) struct Texts {
    /// Name in addresses.
    pub slug: &'static str,
    /// Name shown to the administrator.
    pub label: &'static str,
    /// What it does, in the menu of actions.
    pub description: &'static str,
}

impl Texts {
    pub(super) const fn new(
        slug: &'static str,
        label: &'static str,
        description: &'static str,
    ) -> Self {
        Self {
            slug,
            label,
            description,
        }
    }
}

/// The fields of a submitted form, as they arrive.
pub(super) type Submitted = Result<Form<Vec<(String, String)>>, FormRejection>;

/// The fields of a form or address. Passwords can be among them, so they are
/// cleared from memory afterwards.
#[derive(Default)]
pub(super) struct Values(Vec<(String, String)>);

impl Values {
    pub(super) fn new(fields: Vec<(String, String)>) -> Self {
        Self(fields)
    }

    /// The value of a field, or nothing if it is missing.
    pub(super) fn get<'a>(&'a self, name: &'a str) -> &'a str {
        self.all(name).next().unwrap_or_default()
    }

    /// The values of all fields with this name.
    pub(super) fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        let fields = self.0.iter();
        fields
            .filter(move |(field, _)| field == name)
            .map(|(_, value)| value.as_str())
    }

    /// Whether a checkbox is ticked.
    pub(super) fn is_checked(&self, name: &str) -> bool {
        self.get(name) == "yes"
    }

    pub(super) fn secret(&self, name: &str) -> Secret {
        Secret::from(self.get(name).to_owned())
    }

    /// Refuses a change that cannot be undone unless its target was typed.
    pub(super) fn confirmed(&self, expected: &str) -> Result<(), String> {
        // A text with invisible characters is shown, and so typed, with their
        // codes in their place.
        let typed = self.get("confirm").trim();
        if typed == expected || typed == visible(expected) {
            return Ok(());
        }
        Err(format!(
            "For this change, \"{expected}\" has to be typed exactly."
        ))
    }

    /// A whole number, or nothing if the field is empty.
    pub(super) fn number(&self, name: &str) -> Result<Option<u64>, String> {
        let text = self.get(name).trim();
        if text.is_empty() {
            return Ok(None);
        }
        // The homeserver accepts integers up to 2^53 - 1.
        match text.parse() {
            Ok(number) if number <= crate::tuwunel::NO_LIMIT => Ok(Some(number)),
            _ => Err(format!("\"{text}\" is not a whole number in range.")),
        }
    }

    /// The day before which something is deleted. A day in the future is
    /// refused.
    pub(super) fn deletion_date(&self, name: &str) -> Result<u64, String> {
        let day = self.date(name)?.ok_or("No date was chosen.")?;
        let now = OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000;
        if i128::from(day) > now {
            return Err(format!(
                "{} is in the future. That would delete everything there is, including what \
                 arrives before the deletion runs. Choose today or an earlier day.",
                self.get(name).trim()
            ));
        }
        Ok(day)
    }

    /// The start of a day in UTC, in milliseconds since 1970, or nothing if the
    /// field is empty.
    pub(super) fn date(&self, name: &str) -> Result<Option<u64>, String> {
        let text = self.get(name).trim();
        if text.is_empty() {
            return Ok(None);
        }
        parse_date(text)
            .map(Some)
            .ok_or_else(|| format!("\"{text}\" is not a date from 1971 on, such as 2026-01-31."))
    }
}

impl Drop for Values {
    fn drop(&mut self) {
        for (_, value) in &mut self.0 {
            value.zeroize();
        }
    }
}

fn parse_date(text: &str) -> Option<u64> {
    let mut parts = text.splitn(3, '-');
    let year: i32 = parts.next()?.parse().ok()?;
    let month: u8 = parts.next()?.parse().ok()?;
    let day: u8 = parts.next()?.parse().ok()?;
    let month = Month::try_from(month).ok()?;
    let date = Date::from_calendar_date(year, month, day).ok()?;
    // The homeserver refuses times in 1970 as a likely mistake.
    let seconds = date.midnight().assume_utc().unix_timestamp();
    let milliseconds = u64::try_from(seconds).ok()?.checked_mul(1000)?;
    (year > 1970).then_some(milliseconds)
}

/// Why a form cannot be shown or a change was not made.
#[derive(Debug)]
pub(super) enum Failure {
    /// The request for the change, or one for a form, failed.
    Api(ApiError),
    /// A request before the change failed, so nothing was changed.
    Unchanged(ApiError),
    /// This program does not do it.
    Refused(String),
    /// The homeserver refused; the pages may help to get the right for it.
    Forbidden(ApiError, Vec<(String, String)>),
    /// A change of several things stopped at an error; the text tells how far
    /// it came.
    Partly(ApiError, String),
}

impl From<ApiError> for Failure {
    fn from(error: ApiError) -> Self {
        Self::Api(error)
    }
}

fn refused(detail: String) -> Problem {
    Problem {
        summary: "Not possible".to_owned(),
        detail,
        advice: "Nothing was changed.".to_owned(),
        link: None,
    }
}

/// Shows the forms of a change. `prepare` reads the target anew, so that the
/// form never rests on old data. `back` is the address and label of the page
/// about the target.
pub(super) fn ask<F>(
    context: PageContext,
    info: &PageInfo,
    back: (String, String),
    activity: &str,
    prepare: impl FnOnce(Arc<App>, Arc<Login>) -> F,
) -> Response
where
    F: Future<Output = Result<Vec<view::Form>, Failure>> + Send + 'static,
{
    let Some(login) = context.login().cloned() else {
        return login::required(&context);
    };
    let prepare = prepare(context.app().clone(), login.clone());
    let attempted = activity.to_owned();
    let failed = context.clone();
    page::streamed(&context, info, activity, async move {
        let mut forms = match prepare.await {
            Ok(forms) => forms,
            Err(
                Failure::Api(error)
                | Failure::Unchanged(error)
                | Failure::Forbidden(error, _)
                | Failure::Partly(error, _),
            ) => {
                return Err(failed.problem(&attempted, &error).await);
            }
            Err(Failure::Refused(detail)) => return Err(refused(detail)),
        };
        for form in &mut forms {
            form.ticket = login.tickets().issue();
        }
        let page = view::Forms {
            back: (&back.0, &back.1),
            forms: &forms,
        };
        page.render().map_err(|error| {
            error!(%error, "cannot render a page");
            Problem::internal()
        })
    })
}

/// A change that was carried out.
#[derive(Default)]
pub(super) struct Done {
    /// What more there is to say, such as a number of deleted files.
    pub remark: String,
    /// Further pages about the change.
    pub links: Vec<(String, String)>,
}

/// Carries out a change and shows its outcome. `what` names the change and its
/// target, such as "Lock @alice:example.org"; it is shown and logged, so it
/// must not contain secrets. `ticket` is the mark of the form that was sent; the
/// change is only made if the form was not sent before. `back` is the address and
/// label of the page about the target.
pub(super) fn perform<F>(
    context: PageContext,
    info: &PageInfo,
    what: String,
    back: (String, String),
    ticket: &str,
    work: impl FnOnce(Arc<App>, Arc<Login>) -> F,
) -> Response
where
    F: Future<Output = Result<Done, Failure>> + Send + 'static,
{
    let Some(login) = context.login().cloned() else {
        return login::required(&context);
    };
    if !login.tickets().redeem(ticket) {
        warn!(
            user_id = login.user_id(),
            action = what,
            "refused: form sent again"
        );
        let text = "This form was already sent, or is outdated. See \"Notices\" for what was done, \
                    and open the form again to repeat it.";
        return invalid(&context, text.to_owned());
    }
    let activity = what.clone();
    let running = login.activity().begin(&activity);
    let work = work(context.app().clone(), login.clone());
    login.cache().clear();
    // A task of its own, so that the change is finished, logged and kept even
    // if the browser stops waiting.
    let task = context.app().background.run(async move {
        // A change that is cut off by a crash leaves this line.
        info!(user_id = login.user_id(), action = what, "started");
        let result = work.await;
        // Pages loaded while the change was running may be outdated.
        login.cache().clear();
        let user_id = login.user_id();
        let (text, failed, links, error) = match result {
            Ok(done) => {
                info!(user_id, action = what, "done");
                let text = if done.remark.is_empty() {
                    format!("{what}: done.")
                } else {
                    format!("{what}: done. {}", done.remark)
                };
                (text, false, done.links, None)
            }
            Err(Failure::Api(error)) if error.may_have_been_done() => {
                warn!(user_id, action = what, %error, "outcome unknown");
                let text = format!(
                    "{what}: outcome unknown, {error}. It may have been made, or may still be \
                     in progress; check before you repeat it."
                );
                (text, true, Vec::new(), Some(error))
            }
            Err(Failure::Api(error) | Failure::Unchanged(error)) => {
                warn!(user_id, action = what, %error, "failed");
                let text = format!("{what}: failed: {error}");
                (text, true, Vec::new(), Some(error))
            }
            Err(Failure::Forbidden(error, links)) => {
                warn!(user_id, action = what, %error, "failed");
                let text = format!("{what}: failed: {error}");
                (text, true, links, Some(error))
            }
            Err(Failure::Partly(error, remark)) => {
                warn!(user_id, action = what, %error, remark, "stopped");
                let text = format!("{what}: stopped: {error}. {remark}");
                (text, true, Vec::new(), Some(error))
            }
            Err(Failure::Refused(detail)) => {
                warn!(user_id, action = what, detail, "refused");
                (
                    format!("{what}: not done. {detail}"),
                    true,
                    Vec::new(),
                    None,
                )
            }
        };
        let mut all = vec![back];
        all.extend(links);
        let notice = Notice {
            time: OffsetDateTime::now_utc(),
            text,
            failed,
            links: all,
        };
        login.notices().push(notice.clone());
        drop(running);
        (what, notice, error)
    });
    let failed = context.clone();
    page::streamed_unlisted(&context, info, &activity, async move {
        let (what, notice, error) = task.await.map_err(|error| {
            error!(%error, "a change did not finish");
            Problem::internal()
        })?;
        let outcome = view::Outcome { notice: &notice }.render();
        let outcome = outcome.map_err(|error| {
            error!(%error, "cannot render a page");
            Problem::internal()
        })?;
        let problem = match error {
            Some(error) => {
                let problem = if error.may_have_been_done() {
                    Problem::outcome_unknown(&what, &error)
                } else {
                    failed.problem(&what, &error).await
                };
                problem.to_html(failed.time())
            }
            None => String::new(),
        };
        Ok(problem + &outcome)
    })
}

/// The page shown for input that cannot be used. Nothing was sent.
pub(super) fn invalid(context: &PageContext, text: String) -> Response {
    WebError::InvalidInput(text).into_page(context)
}

/// Head of a page about an action that is not about a user or a room.
fn section_info(title: &str, section: Section) -> PageInfo {
    PageInfo {
        title: vec![title.to_owned(), section.label().to_owned()],
        section: Some(section),
        intro: String::new(),
    }
}

/// Shows a form that needs nothing from the homeserver.
fn show(
    context: &PageContext,
    info: &PageInfo,
    back: (&str, &str),
    mut form: view::Form,
) -> Response {
    let Some(login) = context.login() else {
        return login::required(context);
    };
    form.ticket = login.tickets().issue();
    let forms = [form];
    let page = view::Forms {
        back,
        forms: &forms,
    };
    match askama::Template::render(&page) {
        Ok(html) => page::complete(context, info, StatusCode::OK, &html),
        Err(error) => WebError::from(error).into_page(context),
    }
}

/// The values of a form that a logged in administrator sent, and what `check`
/// makes of them. Otherwise the page that says why not.
pub(super) fn checked<T>(
    context: &PageContext,
    form: Submitted,
    check: impl FnOnce(&Values, &Login) -> Result<T, String>,
) -> Result<(Values, T), Box<Response>> {
    let Some(login) = context.login() else {
        return Err(Box::new(login::required(context)));
    };
    values(form)
        .and_then(|values| {
            let checked = check(&values, login)?;
            Ok((values, checked))
        })
        .map_err(|text| Box::new(invalid(context, text)))
}

/// The values of a submitted form.
fn values(form: Submitted) -> Result<Values, String> {
    match form {
        Ok(axum::extract::Form(fields)) => Ok(Values::new(fields)),
        Err(_) => Err("The form is incomplete.".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(fields: &[(&str, &str)]) -> Values {
        let fields = fields.iter();
        Values::new(
            fields
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
        )
    }

    #[test]
    fn dates_and_numbers_are_checked() {
        let deletion = |text| values(&[("d", text)]).deletion_date("d");
        assert_eq!(deletion("2026-01-31"), Ok(1_769_817_600_000));
        for refused in ["", "tomorrow", "9999-01-01"] {
            assert!(deletion(refused).is_err(), "{refused}");
        }
        let date = |text| values(&[("d", text)]).date("d");
        assert_eq!(date("2026-01-31"), Ok(Some(1_769_817_600_000)));
        assert_eq!(date(""), Ok(None));
        for bad in [
            "1970-05-01",
            "1969-01-01",
            "2026-02-30",
            "2026-13-01",
            "31.01.2026",
            "2026-01",
        ] {
            assert!(date(bad).is_err(), "{bad}");
        }
        let number = |text| values(&[("n", text)]).number("n");
        assert_eq!(number(" 7 "), Ok(Some(7)));
        assert_eq!(number(""), Ok(None));
        for bad in ["-1", "1.5", "x", "9007199254740992"] {
            assert!(number(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn irreversible_changes_need_the_target() {
        assert!(values(&[("confirm", " @a:x ")]).confirmed("@a:x").is_ok());
        for bad in [&[][..], &[("confirm", "@A:x")], &[("confirm", "yes")]] {
            assert!(values(bad).confirmed("@a:x").is_err());
        }
    }
}
