//! Help › About's update check: read the newest release's `latest.json`
//! (core `updates`) and say whether it is newer than this copy.

use crate::{Backend, BackendResult};
use libretune_core::updates::{outcome, parse_feed, UpdateCheck, FEED};

impl Backend {
    /// Fetch the release feed and compare it with `current` (this copy's
    /// version). Gives up after 10 s.
    pub async fn check_for_update(&self, current: String) -> BackendResult<UpdateCheck> {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .user_agent(concat!("LibreTune/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| e.to_string())?;
        let body = client
            .get(FEED)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|e| format!("Couldn't reach GitHub: {e}"))?
            .text()
            .await
            .map_err(|e| format!("Couldn't read the release feed: {e}"))?;
        Ok(outcome(&current, parse_feed(&body)?))
    }
}
