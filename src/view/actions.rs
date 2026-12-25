//! Forms that change something, and what comes of them.

use askama::Template;

use super::{filters, format};
use crate::notices::Notice;

/// One field of a form.
pub(crate) struct Field {
    /// `text`, `password`, `checkbox`, `date`, `number`, `textarea` or
    /// `hidden`.
    pub kind: &'static str,
    pub name: &'static str,
    pub label: String,
    pub value: String,
    pub checked: bool,
    pub required: bool,
}

impl Field {
    fn new(kind: &'static str, name: &'static str, label: &str) -> Self {
        Self {
            kind,
            name,
            label: label.to_owned(),
            value: String::new(),
            checked: false,
            required: false,
        }
    }

    pub(crate) fn text(name: &'static str, label: &str, value: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            ..Self::new("text", name, label)
        }
    }

    pub(crate) fn area(name: &'static str, label: &str, value: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            ..Self::new("textarea", name, label)
        }
    }

    pub(crate) fn password(name: &'static str, label: &str) -> Self {
        Self::new("password", name, label)
    }

    pub(crate) fn date(name: &'static str, label: &str) -> Self {
        Self::new("date", name, label)
    }

    pub(crate) fn number(name: &'static str, label: &str, value: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            ..Self::new("number", name, label)
        }
    }

    pub(crate) fn check(name: &'static str, label: &str, checked: bool) -> Self {
        Self {
            checked,
            ..Self::new("checkbox", name, label)
        }
    }

    pub(crate) fn hidden(name: &'static str, value: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            ..Self::new("hidden", name, "")
        }
    }

    pub(crate) fn required(mut self) -> Self {
        self.required = true;
        self
    }
}

/// A form that names what it will do, and to what.
#[derive(Default)]
pub(crate) struct Form {
    /// What the button does, to what.
    pub heading: String,
    /// Address to which the form is sent.
    pub address: String,
    /// What happens.
    pub effects: Vec<String>,
    /// Things that are affected, one per line.
    pub items: Vec<String>,
    pub fields: Vec<Field>,
    /// Text that has to be typed to confirm something that cannot be undone.
    pub typed: Option<String>,
    pub button: &'static str,
    /// Mark that lets the form be sent once.
    pub ticket: String,
}

/// The forms of a confirmation page.
#[derive(Template)]
#[template(path = "actions/forms.html")]
pub(crate) struct Forms<'a> {
    /// Address and label of the page the user came from.
    pub back: (&'a str, &'a str),
    pub forms: &'a [Form],
}

/// One action on offer.
pub(crate) struct Choice {
    pub address: String,
    pub label: &'static str,
    pub description: &'static str,
}

/// The actions that can be taken on one thing.
#[derive(Template)]
#[template(path = "actions/menu.html")]
pub(crate) struct Menu<'a> {
    pub choices: &'a [Choice],
}

/// The outcome of an action.
#[derive(Template)]
#[template(path = "actions/outcome.html")]
pub(crate) struct Outcome<'a> {
    pub notice: &'a Notice,
}

/// The outcomes of this login's actions.
#[derive(Template)]
#[template(path = "actions/notices.html")]
pub(crate) struct Notices<'a> {
    pub notices: &'a [Notice],
}
