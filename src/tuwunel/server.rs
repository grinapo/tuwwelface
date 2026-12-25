//! Version of the server and its background tasks.

use std::time::{Duration, Instant};

use reqwest::Method;
use serde::Deserialize;

use serde_json::Value;

use super::{Answer, ApiError, Client, Secret};

/// Version of the homeserver and how long it took to ask for it.
#[derive(Clone, Debug)]
pub struct ServerState {
    /// Version text.
    pub version: String,
    /// Duration of the request.
    pub lag: Duration,
}

/// A background task of the homeserver.
#[derive(Debug, Deserialize)]
pub struct Task {
    /// Identifies the task.
    #[serde(default)]
    pub id: String,
    /// `scheduled`, `active`, `complete` or `failed`.
    #[serde(default)]
    pub status: String,
    /// What it does, such as `shutdown_and_purge_room`.
    pub action: String,
    /// The room or user it acts on.
    #[serde(default)]
    pub resource_id: Option<String>,
    /// When it was scheduled, in milliseconds since 1970.
    pub timestamp_ms: u64,
    /// What a completed task reports.
    #[serde(default)]
    pub result: Option<Value>,
    /// Why the task failed.
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Deserialize)]
struct Version {
    server_version: String,
}

#[derive(Deserialize)]
struct Tasks {
    scheduled_tasks: Vec<Task>,
}

impl Client {
    /// Asks for the version, which needs no login and little work.
    pub async fn server_state(&self) -> Result<ServerState, ApiError> {
        let request = self.request(Method::GET, "/_synapse/admin/v1/server_version", None);
        let start = Instant::now();
        let answer: Version = self.send(request, self.short_timeout()).await?;
        Ok(ServerState {
            version: answer.server_version,
            lag: start.elapsed(),
        })
    }

    /// Lists the background tasks that are running now.
    ///
    /// Only administrators may do this, and it is served in every
    /// authentication mode, so it also tells whether a user is one.
    pub async fn active_tasks(&self, token: &Secret) -> Result<Vec<Task>, ApiError> {
        let path = "/_synapse/admin/v1/scheduled_tasks?status=active";
        let request = self.request(Method::GET, path, Some(token));
        let answer: Tasks = self.send(request, self.short_timeout()).await?;
        Ok(answer.scheduled_tasks)
    }

    /// Lists all background tasks that the homeserver remembers, the oldest
    /// first.
    pub async fn tasks(&self, token: &Secret) -> Result<Answer<Vec<Task>>, ApiError> {
        let answer: Answer<Tasks> = self
            .get(token, "/_synapse/admin/v1/scheduled_tasks")
            .await?;
        Ok(answer.map(|tasks| tasks.scheduled_tasks))
    }
}
