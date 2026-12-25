//! What the log tells, and what it must not.

mod common;

use std::io;
use std::sync::{Arc, Mutex};

use common::forms::{encoded, send};
use common::homeserver::PASSWORD;
use common::setup::Setup;
use serde_json::json;
use tracing_subscriber::fmt::MakeWriter;

const TOKEN: &str = "registration-secret";
const SEARCH: &str = "searched-for-this";

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl io::Write for Log {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buffer);
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Log {
    type Writer = Self;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

#[tokio::test]
async fn the_log_tells_what_happened_without_secrets() {
    let log = Log::default();
    tracing_subscriber::fmt()
        .with_env_filter("debug")
        .with_ansi(false)
        .with_writer(log.clone())
        .init();
    let setup = Setup::new().await;
    setup.homeserver.set(|state| {
        let path = format!("/_synapse/admin/v1/registration_tokens/{TOKEN}");
        state.answers.insert(format!("DELETE {path}"), json!({}));
    });
    let cookie = setup.login_admin().await;
    setup.page("/status", &cookie).await;
    setup.page(&format!("/users?q={SEARCH}"), &cookie).await;
    let outcome = send(&setup, &cookie, "/tokens/delete", &[("token", TOKEN)]).await;
    assert!(outcome.contains(": done."), "{outcome}");
    setup.post("/logout", &cookie, encoded(&[])).await;

    let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    for secret in [TOKEN, PASSWORD, SEARCH, "admin-token-1"] {
        assert!(!log.contains(secret), "{secret} in the log:\n{log}");
    }
    let line = |parts: &[&str]| {
        let found = log
            .lines()
            .any(|line| parts.iter().all(|part| line.contains(part)));
        assert!(found, "no line with {parts:?}:\n{log}");
    };
    line(&[
        " INFO ",
        "logged in",
        "method=\"password\"",
        "address=127.0.0.1",
    ]);
    line(&[" INFO ", "logged out", "revoke=true"]);
    line(&[" INFO ", "answered", "path=\"/users\""]);
    line(&["DEBUG ", "answered", "path=\"/status\""]);
    // The change and its request to the homeserver carry the number of the
    // request of the browser.
    line(&[" INFO ", "started", "path=\"/tokens/delete\"", "number="]);
    line(&[
        "DEBUG ",
        "request to the homeserver",
        "registration_tokens/[token]",
        "method=DELETE",
        "path=\"/tokens/delete\"",
        "status=200",
    ]);
    // Content that follows the frame of a page too.
    line(&["request to the homeserver", "path=\"/users\"", "status=404"]);
}
