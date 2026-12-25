//! Fills in and sends the forms of changes.

use super::setup::Setup;

pub fn encoded(fields: &[(&str, &str)]) -> String {
    let mut url = reqwest::Url::parse("http://x/").unwrap();
    url.query_pairs_mut().extend_pairs(fields);
    url.query().unwrap_or_default().to_owned()
}

/// The mark of a form that was just shown, or nothing if none was.
pub async fn ticket(setup: &Setup, cookie: &str) -> String {
    let html = setup.page("/users/new", cookie).await;
    let rest = html
        .split_once("name=\"ticket\" value=\"")
        .map(|(_, rest)| rest);
    let ticket = rest.and_then(|rest| rest.split_once('"'));
    ticket.map_or_else(String::new, |(ticket, _)| ticket.to_owned())
}

/// Sends a form, as if it had just been shown, and returns the page that
/// follows.
pub async fn send(setup: &Setup, cookie: &str, path: &str, fields: &[(&str, &str)]) -> String {
    let ticket = ticket(setup, cookie).await;
    let mut fields = fields.to_vec();
    fields.push(("ticket", &ticket));
    let response = setup.post(path, cookie, encoded(&fields)).await;
    response.text().await.unwrap()
}
