//! The update check: read the newest release's `latest.json` (core `updates`)
//! and say whether it is newer than this copy. A nightly reads the nightlies'
//! too.

use crate::{Backend, BackendResult};
use libretune_core::updates::{
    is_nightly, newest, outcome, parse_feed, Release, UpdateCheck, FEED, NIGHTLY_FEED,
};

/// Read one feed; `None` when there is no such file (no nightly has been
/// published with one yet).
async fn read(client: &reqwest::Client, feed: &str) -> Result<Option<Release>, String> {
    let response = client
        .get(feed)
        .send()
        .await
        .map_err(|e| format!("Couldn't reach GitHub: {e}"))?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let body = response
        .error_for_status()
        .map_err(|e| format!("Couldn't reach GitHub: {e}"))?
        .text()
        .await
        .map_err(|e| format!("Couldn't read the release feed: {e}"))?;
    parse_feed(&body).map(Some)
}

async fn check(
    client: &reqwest::Client,
    current: &str,
    feed: &str,
    nightly_feed: &str,
) -> Result<UpdateCheck, String> {
    if !is_nightly(current) {
        let release = read(client, feed).await?.ok_or("No release found")?;
        return Ok(outcome(current, release));
    }
    let (release, nightly) = tokio::join!(read(client, feed), read(client, nightly_feed));
    match (release?, nightly?) {
        (Some(r), n) => Ok(newest(current, r, n)),
        (None, Some(n)) => Ok(outcome(current, n)),
        (None, None) => Err("No release found".into()),
    }
}

impl Backend {
    /// Fetch the release feed (and for a nightly the nightlies') and compare
    /// it with `current` (this copy's version). Gives up after 10 s.
    pub async fn check_for_update(&self, current: String) -> BackendResult<UpdateCheck> {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .user_agent(concat!("LibreTune/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(check(&client, &current, FEED, NIGHTLY_FEED).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::check;
    use libretune_core::updates::UpdateCheck;
    use std::io::{Read as _, Write as _};

    /// Answer every request on this machine: "/release" and "/nightly" with
    /// the version given, or 404 for `None`.
    fn serve(release: Option<&'static str>, nightly: Option<&'static str>) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for to in listener.incoming() {
                let mut to = to.unwrap();
                let mut request = Vec::new();
                let mut byte = [0];
                while !request.ends_with(b"\r\n\r\n") && to.read(&mut byte).unwrap() == 1 {
                    request.push(byte[0]);
                }
                let nightly_asked = request.starts_with(b"GET /nightly");
                let answer = match if nightly_asked { nightly } else { release } {
                    Some(v) => {
                        let body = format!(r#"{{"version":"{v}"}}"#);
                        format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
                    }
                    None => {
                        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            .into()
                    }
                };
                let _ = to.write_all(answer.as_bytes());
            }
        });
        base
    }

    async fn offered(
        current: &str,
        release: Option<&'static str>,
        nightly: Option<&'static str>,
    ) -> Result<Option<String>, String> {
        let base = serve(release, nightly);
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let (feed, nightlies) = (format!("{base}/release"), format!("{base}/nightly"));
        let found = check(&client, current, &feed, &nightlies).await?;
        Ok(match found {
            UpdateCheck::Available(r) => Some(r.version),
            UpdateCheck::UpToDate { .. } => None,
        })
    }

    #[tokio::test]
    async fn only_a_nightly_hears_of_nightlies() {
        let (tonight, stable) = ("0.2.0-nightly.20261226", Some("0.1.2"));
        let hears = offered("0.2.0-nightly.20261225", stable, Some(tonight)).await;
        assert_eq!(hears, Ok(Some(tonight.into())));
        assert_eq!(offered("0.1.2", stable, Some(tonight)).await, Ok(None));
        // Before the first nightly with a feed.
        let hears = offered("0.2.0-nightly.20261225", stable, None).await;
        assert_eq!(hears, Ok(None));
        assert!(offered("0.1.2", None, None).await.is_err());
    }
}
