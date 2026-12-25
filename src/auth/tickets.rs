//! Single-use marks of the forms that change something, so that a form that is
//! sent again, by reloading a page or clicking twice, changes nothing.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

use tower_sessions::session::Id;

/// How many shown and not yet sent forms are remembered for one login.
const MAX_OPEN: usize = 100;

/// The marks of the forms that a login was shown, the oldest first.
#[derive(Default)]
pub struct Tickets(Mutex<VecDeque<String>>);

impl Tickets {
    /// A mark for a new form.
    pub fn issue(&self) -> String {
        // Session IDs are random and not guessable.
        let ticket = Id::default().to_string();
        let mut open = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        open.push_back(ticket.clone());
        if open.len() > MAX_OPEN {
            open.pop_front();
        }
        ticket
    }

    /// Whether the mark is one of an open form, which it then no longer is.
    pub fn redeem(&self, ticket: &str) -> bool {
        let mut open = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let found = open.iter().position(|entry| entry == ticket);
        found.is_some_and(|at| open.remove(at).is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ticket_is_good_once() {
        let tickets = Tickets::default();
        let (first, second) = (tickets.issue(), tickets.issue());
        assert_ne!(first, second);
        assert!(tickets.redeem(&first));
        assert!(!tickets.redeem(&first));
        assert!(!tickets.redeem("") && !tickets.redeem("x"));
        for _ in 0..MAX_OPEN {
            tickets.issue();
        }
        assert!(!tickets.redeem(&second), "the oldest is forgotten");
    }
}
