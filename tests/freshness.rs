//! That no old data is shown after a change.

mod common;

use std::time::Duration;

use common::forms::send;
use common::setup::Setup;
use serde_json::json;
use tokio::time::sleep;

const PAGE: &str = "/users/%40alice%3Aexample.org";
const USER: &str = "/_synapse/admin/v2/users/%40alice%3Aexample.org";

#[tokio::test]
async fn a_page_loading_during_a_change_is_not_kept() {
    let setup = Setup::new().await;
    let read = format!("GET {USER}");
    setup.homeserver.set(|state| {
        let account = json!({ "name": "@alice:example.org", "locked": false });
        state.answers.insert(USER.to_owned(), account);
        state.answers.insert(format!("PUT {USER}"), json!({}));
        state.late.insert(read.clone(), Duration::from_secs(1));
    });
    let cookie = setup.login_admin().await;

    // The answer to the page is on its way while the user is locked.
    let (_, outcome) = tokio::join!(setup.page(PAGE, &cookie), async {
        sleep(Duration::from_millis(300)).await;
        setup.homeserver.set(|state| state.late.clear());
        let lock = format!("{PAGE}/actions/lock");
        send(&setup, &cookie, &lock, &[]).await
    });
    assert!(outcome.contains(": done."), "{outcome}");
    setup.homeserver.take_requests();
    setup.page(PAGE, &cookie).await;
    let requests = setup.homeserver.take_requests();
    assert_eq!(requests, [format!("{read}?")]);

    // Without a change the answer is kept.
    setup.page(PAGE, &cookie).await;
    assert_eq!(setup.homeserver.take_requests(), Vec::<String>::new());
}
