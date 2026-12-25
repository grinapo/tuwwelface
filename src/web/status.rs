//! Status line: the homeserver's version and lag, and everything that is
//! running. The browser asks for it regularly.

use std::time::Duration;

use askama::Template;
use axum::response::{Html, IntoResponse, Response};
use time::OffsetDateTime;

use super::error::WebError;
use super::page::PageContext;
use crate::tuwunel::ApiError;
use crate::tuwunel::server::{ServerState, Task};
use crate::view::format::{clock, seconds};
use crate::view::{StatusFragment, StatusView};

/// Seconds between two requests while something is running.
const BUSY_INTERVAL: u32 = 2;
/// Seconds between two requests otherwise.
const IDLE_INTERVAL: u32 = 15;

/// Asks the homeserver and answers with the status line only.
pub(super) async fn show(context: PageContext) -> Response {
    let app = context.app();
    let view = match context.login().cloned() {
        None => ended(),
        Some(login) => {
            let (state, tasks) = tokio::join!(
                app.client.server_state(),
                app.client.active_tasks(login.token())
            );
            app.set_server_state(state.as_ref().ok().cloned());
            if tasks.as_ref().is_err_and(ApiError::is_unknown_token) {
                app.sessions.end(context.session()).await;
                ended()
            } else {
                let own = login.activity().list();
                view(&state, &tasks, own, context.time())
            }
        }
    };
    match (StatusFragment { status: view }).render() {
        Ok(html) => Html(html).into_response(),
        Err(error) => WebError::from(error).into_page(&context),
    }
}

/// What is known without asking the homeserver, for the start of a page.
pub(super) fn known(context: &PageContext) -> StatusView {
    let mut status = StatusView::default();
    if let Some(login) = context.login() {
        status.poll = Some(format!("load, every {IDLE_INTERVAL}s"));
        status.server = context.app().server_state().as_ref().map(describe);
        status.running = login.activity().list().into_iter().map(own_line).collect();
    }
    status
}

fn ended() -> StatusView {
    StatusView {
        ended: true,
        ..StatusView::default()
    }
}

fn view(
    state: &Result<ServerState, ApiError>,
    tasks: &Result<Vec<Task>, ApiError>,
    own: Vec<(String, Duration)>,
    now: OffsetDateTime,
) -> StatusView {
    let mut running: Vec<_> = own.into_iter().map(own_line).collect();
    let mut problem = None;
    match tasks {
        Ok(tasks) => running.extend(tasks.iter().map(|task| task_line(task, now))),
        Err(error) => problem = Some(format!("Cannot list the server's tasks: {error}")),
    }
    let server = match state {
        Ok(state) => Some(describe(state)),
        Err(error) => {
            problem = Some(format!("No server status: {error}"));
            None
        }
    };
    let interval = if running.is_empty() {
        IDLE_INTERVAL
    } else {
        BUSY_INTERVAL
    };
    StatusView {
        poll: Some(format!("every {interval}s")),
        server,
        checked: Some(clock(now)),
        problem,
        running,
        ended: false,
    }
}

fn describe(state: &ServerState) -> String {
    format!(
        "tuwunel {} | lag {} ms",
        state.version,
        state.lag.as_millis()
    )
}

fn own_line((description, duration): (String, Duration)) -> String {
    format!("{description}, {}", seconds(duration))
}

fn task_line(task: &Task, now: OffsetDateTime) -> String {
    let now = u64::try_from(now.unix_timestamp_nanos() / 1_000_000).unwrap_or(0);
    let duration = Duration::from_millis(now.saturating_sub(task.timestamp_ms));
    let target = task.resource_id.as_deref().unwrap_or("unknown target");
    format!("Server: {} {target}, {}", task.action, seconds(duration))
}
