//! Records, for measurements, which fields the answers of the homeserver have
//! and how long decoding them takes. Values are never recorded.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::time::Duration;

use serde_json::Value;

/// Largest number of different fields that are recorded.
const MAX_FIELDS: usize = 300;
/// Objects under these names are keyed by or filled by users, so their keys
/// are not looked at.
const PRIVATE: [&str; 7] = [
    "account_data",
    "content",
    "devices",
    "global",
    "prev_content",
    "rooms",
    "unsigned",
];

/// What the answers to some work looked like.
#[derive(Default)]
pub struct Observed {
    /// Field paths, such as `users[].name`, and the JSON types seen there.
    pub fields: BTreeMap<String, BTreeSet<&'static str>>,
    /// Time spent decoding JSON into the types of this program.
    pub decoding: Duration,
}

tokio::task_local! {
    static OBSERVED: RefCell<Observed>;
}

/// Runs `work` and records the answers that it receives.
pub async fn observe<T>(work: impl Future<Output = T>) -> (T, Observed) {
    OBSERVED
        .scope(RefCell::default(), async {
            let result = work.await;
            (result, OBSERVED.with(RefCell::take))
        })
        .await
}

/// Called for every successful JSON answer. Costs nothing unless observed.
pub(super) fn answer(body: &[u8], decoding: Duration) {
    // An error means that nobody is observing.
    let _ = OBSERVED.try_with(|observed| {
        let observed = &mut *observed.borrow_mut();
        observed.decoding += decoding;
        if let Ok(value) = serde_json::from_slice::<Value>(body) {
            record(&mut observed.fields, String::new(), &value);
        }
    });
}

/// Whether a key is the name of a field, and not an ID or other content.
fn is_field_name(key: &str) -> bool {
    !key.is_empty() && key.len() <= 32 && key.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

fn record(fields: &mut BTreeMap<String, BTreeSet<&'static str>>, path: String, value: &Value) {
    let kind = match value {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    };
    if fields.len() >= MAX_FIELDS && !fields.contains_key(&path) {
        return;
    }
    fields.entry(path.clone()).or_default().insert(kind);
    match value {
        Value::Array(items) => {
            for item in items {
                record(fields, format!("{path}[]"), item);
            }
        }
        Value::Object(map) => {
            let name = path.rsplit('.').next().unwrap_or_default();
            if PRIVATE.contains(&name) {
                return;
            }
            for (key, item) in map {
                let key = if is_field_name(key) { key } else { "*" };
                record(fields, format!("{path}.{key}"), item);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_field_names_and_types_are_recorded() {
        let body = json!({
            "users": [{ "name": "@secret:example.org", "n": 1 }, { "name": null }],
            "memberships": { "!secret:example.org": "join" },
            "content": { "secretkey": "secret" },
            "devices": { "secretdevice": {} },
        });
        let mut fields = BTreeMap::new();
        record(&mut fields, String::new(), &body);
        let paths: Vec<_> = fields.keys().map(String::as_str).collect();
        assert_eq!(
            paths,
            [
                "",
                ".content",
                ".devices",
                ".memberships",
                ".memberships.*",
                ".users",
                ".users[]",
                ".users[].n",
                ".users[].name",
            ]
        );
        let name = &fields[".users[].name"];
        assert!(name.iter().eq(&["null", "string"]));
        assert!(!format!("{fields:?}").contains("secret"));
    }
}
