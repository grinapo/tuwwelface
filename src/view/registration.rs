//! Registration tokens.

use askama::Template;

use super::table::{Column, Key, KeyOf, Rows};
use super::{filters, format};
use crate::tuwunel::registration::RegistrationToken;

/// Columns of the registration tokens.
pub(crate) const LIST: &[Column<KeyOf<RegistrationToken>>] = &[
    Column::text("token", "Token", |t| Key::text(&t.token)),
    Column::number("used", "Used", |t| Key::count(t.completed)),
    Column::number("allowed", "Allowed uses", |t| Key::count(t.uses_allowed)),
    Column::text("expires", "Valid until", |t| Key::time(t.expiry_time)),
];

/// All valid registration tokens.
#[derive(Template)]
#[template(path = "tokens.html")]
pub(crate) struct List<'a> {
    pub list: Rows<'a, RegistrationToken>,
}
