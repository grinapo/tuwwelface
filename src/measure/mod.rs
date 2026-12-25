//! Read-only measurements of a live homeserver, written to a file that can be
//! given to developers.
//!
//! The file must not contain personal data: no names, IDs, addresses, texts or
//! tokens, only numbers, durations, field names and fixed words.

mod probes;

use std::fmt::Display;
use std::fs::{File, OpenOptions};
use std::future::Future;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use tracing::{info, warn};

use crate::tuwunel::observe::observe;
use crate::tuwunel::{ApiError, Client, Secret};
use probes::FEW;

/// Where measurements go, and whether some are being made.
pub struct Measurements {
    path: PathBuf,
    file: Mutex<File>,
    running: AtomicBool,
}

/// Marks a run until it is dropped.
pub struct Run<'a>(&'a Measurements);

impl Drop for Run<'_> {
    fn drop(&mut self) {
        self.0.running.store(false, Ordering::Release);
    }
}

impl Measurements {
    /// Opens the file, to which results are added. A new file can only be read
    /// by its owner.
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(path)?;
        Ok(Self {
            path: path.to_owned(),
            file: Mutex::new(file),
            running: AtomicBool::new(false),
        })
    }

    /// The file that receives the results.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether measurements are being made.
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    /// Claims the right to measure, unless a run is going on.
    pub fn start(&self) -> Option<Run<'_>> {
        let was_running = self.running.swap(true, Ordering::AcqRel);
        (!was_running).then(|| Run(self))
    }

    fn line(&self, line: impl Display) {
        let mut file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        if let Err(error) = writeln!(file, "{line}") {
            warn!(%error, "cannot write a measurement");
        }
    }
}

/// What a failure was, without any text that the homeserver chose.
fn kind(error: &ApiError) -> String {
    match error {
        ApiError::Unreachable(_) => "unreachable".to_owned(),
        ApiError::Disconnected(_) => "disconnected".to_owned(),
        ApiError::Timeout(_) => "timeout".to_owned(),
        ApiError::Refused { status, code, .. } => {
            let is_code = code.len() <= 40
                && code.starts_with("M_")
                && code.bytes().all(|b| b.is_ascii_uppercase() || b == b'_');
            let code = if is_code { code.as_str() } else { "other code" };
            format!("refused, HTTP {}, {code}", status.as_u16())
        }
        // These details are made by this program and quote nothing.
        ApiError::Unexpected { status, detail } => {
            format!("unexpected, HTTP {}, {detail}", status.as_u16())
        }
    }
}

struct Measurer<'a> {
    log: &'a Measurements,
    client: &'a Client,
    token: &'a Secret,
    /// Set when the token stops working, so that nothing more is asked.
    ended: AtomicBool,
}

impl Measurer<'_> {
    /// Makes one request, or a few that belong together, and records time,
    /// outcome and fields. `count` tells how many entries an answer has.
    async fn call<T>(
        &self,
        what: &str,
        work: impl Future<Output = Result<T, ApiError>>,
        count: impl FnOnce(&T) -> String,
    ) -> Option<T> {
        if self.ended.load(Ordering::Relaxed) {
            return None;
        }
        let started = Instant::now();
        let (result, observed) = observe(work).await;
        let ms = started.elapsed().as_millis();
        let decode = observed.decoding.as_millis();
        let outcome = match &result {
            Ok(value) => format!("ok, {}", count(value)),
            Err(error) => kind(error),
        };
        self.log.line(format_args!(
            "{what}: {ms} ms, decoding {decode} ms, {outcome}"
        ));
        if !observed.fields.is_empty() {
            let fields: Vec<_> = observed
                .fields
                .iter()
                .map(|(path, kinds)| {
                    let kinds: Vec<_> = kinds.iter().copied().collect();
                    format!("{path}:{}", kinds.join("|"))
                })
                .collect();
            self.log
                .line(format_args!("  fields of {what}: {}", fields.join(" ")));
        }
        if result.as_ref().is_err_and(ApiError::is_unknown_token) {
            self.ended.store(true, Ordering::Relaxed);
        }
        result.ok()
    }
}

/// Measures and writes the results. `server` is the name of the homeserver.
/// Messages of a few rooms are read only if asked for.
pub async fn run(
    log: &Measurements,
    client: &Client,
    token: &Secret,
    server: &str,
    read_messages: bool,
) {
    let measurer = Measurer {
        log,
        client,
        token,
        ended: AtomicBool::new(false),
    };
    info!("measurements started");
    let build = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    log.line(format_args!(
        "== tuwwelface {} {build} build, messages {}",
        env!("CARGO_PKG_VERSION"),
        if read_messages { "read" } else { "not read" },
    ));
    let started = Instant::now();
    measurer.server().await;
    measurer.users().await;
    let rooms = measurer.rooms().await;
    if read_messages {
        for room in rooms.iter().take(FEW) {
            measurer.messages(room).await;
        }
    }
    measurer.media(server).await;
    measurer.others().await;
    let how = if measurer.ended.load(Ordering::Relaxed) {
        "stopped, the login ended"
    } else {
        "complete"
    };
    let seconds = started.elapsed().as_secs();
    log.line(format_args!("== {how} after {seconds} s"));
    info!(seconds, outcome = how, "measurements finished");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_are_described_without_texts_of_the_homeserver() {
        let refused = |code: &str| ApiError::Refused {
            status: reqwest::StatusCode::NOT_FOUND,
            code: code.to_owned(),
            message: "secret".to_owned(),
        };
        assert_eq!(
            kind(&refused("M_NOT_FOUND")),
            "refused, HTTP 404, M_NOT_FOUND"
        );
        assert_eq!(kind(&refused("M_secret")), "refused, HTTP 404, other code");
        let unreachable = ApiError::Unreachable("secret.example.org".to_owned());
        assert_eq!(kind(&unreachable), "unreachable");
    }
}
