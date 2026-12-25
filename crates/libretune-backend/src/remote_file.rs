//! A file on the web, read a piece at a time: for taking a few small files
//! out of a large archive without downloading it.

use std::collections::HashMap;
use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom};

use reqwest::header::{CONTENT_RANGE, RANGE};
use reqwest::StatusCode;
use tokio::runtime::Handle;

/// How much is asked for at once.
const PIECE: u64 = 64 * 1024;

/// How many pieces a file may take (4 MB), in case it isn't what it seemed.
const PIECES_MAX: usize = 64;

/// Reading blocks, so use it on a thread that may
/// ([`tokio::task::spawn_blocking`]), inside the runtime.
pub struct RemoteFile {
    client: reqwest::Client,
    url: String,
    runtime: Handle,
    len: u64,
    at: u64,
    pieces: HashMap<u64, Vec<u8>>,
}

impl RemoteFile {
    /// Fails when the server can't send parts of a file.
    pub fn open(client: reqwest::Client, url: String) -> Result<Self> {
        let mut file = Self {
            client,
            url,
            runtime: Handle::try_current().map_err(Error::other)?,
            len: 0,
            at: 0,
            pieces: HashMap::new(),
        };
        let (first, len) = file.runtime.block_on(file.fetch(0))?;
        file.len = len;
        file.pieces.insert(0, first);
        Ok(file)
    }

    /// Piece `n`, and how long the whole file is.
    async fn fetch(&self, n: u64) -> Result<(Vec<u8>, u64)> {
        let start = n * PIECE;
        let mut answer = self
            .client
            .get(&self.url)
            .header(RANGE, format!("bytes={start}-{}", start + PIECE - 1))
            .send()
            .await
            .map_err(Error::other)?;
        if answer.status() != StatusCode::PARTIAL_CONTENT {
            return Err(Error::other(format!(
                "asked for a part of the file, the server answered {}",
                answer.status()
            )));
        }
        let len = answer
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| {
                let (part, len) = v.strip_prefix("bytes ")?.split_once('/')?;
                let (from, _) = part.split_once('-')?;
                (from.parse() == Ok(start)).then(|| len.parse::<u64>().ok())?
            })
            .ok_or_else(|| Error::other("the server doesn't say which part it sent"))?;
        let expected = PIECE.min(len.saturating_sub(start)) as usize;
        let mut bytes = Vec::with_capacity(expected);
        while let Some(chunk) = answer.chunk().await.map_err(Error::other)? {
            bytes.extend_from_slice(&chunk);
            if bytes.len() > expected {
                break;
            }
        }
        if bytes.len() != expected {
            return Err(Error::other("the server sent another length than it said"));
        }
        Ok((bytes, len))
    }
}

impl Read for RemoteFile {
    fn read(&mut self, out: &mut [u8]) -> Result<usize> {
        if self.at >= self.len || out.is_empty() {
            return Ok(0);
        }
        let n = self.at / PIECE;
        if !self.pieces.contains_key(&n) {
            if self.pieces.len() >= PIECES_MAX {
                return Err(Error::other("too much of the file would be needed"));
            }
            let (piece, len) = self.runtime.block_on(self.fetch(n))?;
            if len != self.len {
                return Err(Error::other("the file changed while it was read"));
            }
            self.pieces.insert(n, piece);
        }
        let left = &self.pieces[&n][(self.at % PIECE) as usize..];
        let count = left.len().min(out.len());
        out[..count].copy_from_slice(&left[..count]);
        self.at += count as u64;
        Ok(count)
    }
}

impl Seek for RemoteFile {
    fn seek(&mut self, to: SeekFrom) -> Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.len.checked_add_signed(by),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
        };
        self.at = at.ok_or_else(|| Error::new(ErrorKind::InvalidInput, "before the start"))?;
        Ok(self.at)
    }
}

/// `bytes` served as a server that sends parts does.
#[cfg(test)]
pub fn serve_range(bytes: &[u8], range: Option<&str>) -> axum::response::Response {
    use axum::response::IntoResponse;
    let part = range.and_then(|r| {
        let (from, to) = r.strip_prefix("bytes=")?.split_once('-')?;
        let (from, to): (usize, usize) = (from.parse().ok()?, to.parse().ok()?);
        Some((from, to.min(bytes.len() - 1)))
    });
    let Some((from, to)) = part else {
        return bytes.to_vec().into_response();
    };
    (
        axum::http::StatusCode::PARTIAL_CONTENT,
        [(
            "content-range",
            format!("bytes {from}-{to}/{}", bytes.len()),
        )],
        bytes[from..=to].to_vec(),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::{serve_range, RemoteFile, PIECE};
    use axum::http::HeaderMap;
    use std::io::{Read, Seek, SeekFrom};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// Serves `len` bytes, by parts or not; the count is of requests.
    async fn server(len: usize, by_parts: bool) -> (String, Arc<AtomicUsize>) {
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        let bytes: Arc<Vec<u8>> = Arc::new((0..len).map(|i| (i % 251) as u8).collect());
        let router = axum::Router::new().fallback(move |headers: HeaderMap| {
            count.fetch_add(1, Ordering::Relaxed);
            let bytes = bytes.clone();
            async move {
                let range = headers.get("range").and_then(|v| v.to_str().ok());
                serve_range(&bytes, range.filter(|_| by_parts))
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/x.zip", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await });
        (url, asked)
    }

    #[tokio::test]
    async fn only_the_pieces_read_are_fetched_and_each_once() {
        let len = PIECE as usize * 10 + 100;
        let (url, asked) = server(len, true).await;
        tokio::task::spawn_blocking(move || {
            let mut file = RemoteFile::open(reqwest::Client::new(), url).unwrap();
            let mut end = Vec::new();
            file.seek(SeekFrom::End(-50)).unwrap();
            file.read_to_end(&mut end).unwrap();
            let expected: Vec<u8> = (len - 50..len).map(|i| (i % 251) as u8).collect();
            assert_eq!(end, expected);

            // Across the border of two pieces, twice.
            for _ in 0..2 {
                let mut four = [0; 4];
                file.seek(SeekFrom::Start(PIECE - 2)).unwrap();
                file.read_exact(&mut four).unwrap();
                let expected = [PIECE - 2, PIECE - 1, PIECE, PIECE + 1].map(|i| i % 251);
                assert_eq!(four.map(u64::from), expected);
            }
            assert!(file.seek(SeekFrom::Current(-(len as i64))).is_err());
        })
        .await
        .unwrap();
        assert_eq!(asked.load(Ordering::Relaxed), 3, "the first, last, second");
    }

    #[tokio::test]
    async fn a_server_that_sends_everything_is_refused() {
        let (url, _) = server(100, false).await;
        let refused = tokio::task::spawn_blocking(move || {
            RemoteFile::open(reqwest::Client::new(), url).err()
        });
        let why = refused.await.unwrap().unwrap().to_string();
        assert!(why.contains("200"), "{why}");
    }
}
