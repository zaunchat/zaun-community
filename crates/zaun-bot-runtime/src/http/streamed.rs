//! `http.fetch-stream` (zaun:bot 1.1.0): a request whose body the bot reads in pieces as it
//! arrives, for server-sent events, long polls and large bodies. The same grant, address and
//! header rules as [`fetch`](super::fetch); a reader thread per stream fills a small bounded
//! queue, so a bot that stops reading stops the transfer.

use std::collections::HashMap;
use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, bounded};

use super::request::{Request, map_error, prepare};
use super::{HttpConfig, HttpError};
use crate::grants::Capabilities;

/// Streams a bot may hold open at once; reader threads of closed streams that have not
/// ended yet count too.
pub const STREAMS_MAX: usize = 4;
/// The most one stream carries, bytes.
pub const STREAM_BYTES_MAX: u64 = 256 << 20;
/// The most one read returns, bytes.
pub const READ_MAX: u32 = 1 << 20;
/// The longest a read waits for bytes.
pub const WAIT_MAX: Duration = Duration::from_secs(10);
/// A stream not read for this long is closed.
pub const IDLE: Duration = Duration::from_secs(60);
/// How long a stream may last in all.
const LIFETIME: Duration = Duration::from_secs(3_600);
/// One queued piece, bytes, and how many pieces the queue holds.
const PIECE: usize = 64 << 10;
const QUEUED: usize = 16;

/// What the reader thread sends: a piece, or the reason the body broke off.
type Piece = Result<Vec<u8>, String>;

struct Open {
    rx: Receiver<Piece>,
    /// Bytes received but not yet read by the bot.
    left: Vec<u8>,
    read_at: Instant,
}

/// One bot instance's open streams.
#[derive(Default)]
pub struct Streams {
    open: HashMap<u32, Open>,
    next: u32,
    /// Reader threads still running, closed streams' included.
    readers: Arc<AtomicUsize>,
}

impl std::fmt::Debug for Streams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Streams")
            .field("open", &self.open.len())
            .finish()
    }
}

/// A started stream: its id, status and headers.
pub type Head = (u32, u16, Vec<(String, String)>);

struct Counted(Arc<AtomicUsize>);

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn pump(mut body: Box<dyn Read + Send>, tx: &crossbeam_channel::Sender<Piece>) {
    let mut buf = vec![0u8; PIECE];
    loop {
        let piece = match body.read(&mut buf) {
            Ok(0) => return,
            Ok(n) => Ok(buf[..n].to_vec()),
            Err(e) => Err(e.to_string()),
        };
        let end = piece.is_err();
        if tx.send(piece).is_err() || end {
            return;
        }
    }
}

impl Streams {
    /// Closes streams the bot has not read for [`IDLE`].
    fn expire(&mut self) {
        let now = crate::clock::now();
        self.open
            .retain(|_, s| now.duration_since(s.read_at) < IDLE);
    }

    /// Sends `req` and starts reading its body on a thread of its own.
    ///
    /// # Errors
    /// [`HttpError`]; `Transport("too many streams")` past [`STREAMS_MAX`].
    pub fn start(
        &mut self,
        config: &HttpConfig,
        caps: &Capabilities,
        req: Request,
    ) -> Result<Head, HttpError> {
        self.expire();
        if self.readers.load(Ordering::SeqCst) >= STREAMS_MAX {
            return Err(HttpError::Transport("too many streams".to_owned()));
        }
        let open = req.timeout_ms.map_or(config.timeout, |ms| {
            config.timeout.min(Duration::from_millis(u64::from(ms)))
        });
        let (agent, request) = prepare(config, caps, req, |b| {
            b.timeout_connect(Some(open))
                .timeout_recv_response(Some(open))
                .timeout_recv_body(Some(LIFETIME))
        })?;
        let response = agent.run(request).map_err(map_error)?;
        let status = response.status().as_u16();
        let headers = super::request::headers(&response);
        let body: Box<dyn Read + Send> = Box::new(
            response
                .into_body()
                .into_with_config()
                .limit(STREAM_BYTES_MAX)
                .reader(),
        );
        let (tx, rx) = bounded(QUEUED);
        self.readers.fetch_add(1, Ordering::SeqCst);
        let counted = Counted(Arc::clone(&self.readers));
        std::thread::Builder::new()
            .name("zaun-bot-http-stream".to_owned())
            .spawn(move || {
                let _counted = counted;
                pump(body, &tx);
            })
            .map_err(|e| HttpError::Transport(e.to_string()))?;
        self.next = self.next.wrapping_add(1).max(1);
        let id = self.next;
        let read_at = crate::clock::now();
        let left = Vec::new();
        self.open.insert(id, Open { rx, left, read_at });
        Ok((id, status, headers))
    }

    /// Up to `max` bytes of stream `id`, waiting at most `wait` for the first: `Some(empty)`
    /// when none came, `None` at the end of the body (the stream is then closed).
    ///
    /// # Errors
    /// `Transport("unknown stream")`, or the reason the body broke off (the stream closes).
    pub fn read(
        &mut self,
        id: u32,
        max: u32,
        wait: Duration,
    ) -> Result<Option<Vec<u8>>, HttpError> {
        self.expire();
        let max = usize::try_from(max.clamp(1, READ_MAX)).unwrap_or(PIECE);
        let s = self
            .open
            .get_mut(&id)
            .ok_or_else(|| HttpError::Transport("unknown stream".to_owned()))?;
        s.read_at = crate::clock::now();
        let mut ended = None;
        if s.left.is_empty() {
            match s.rx.recv_timeout(wait.min(WAIT_MAX)) {
                Ok(Ok(piece)) => s.left = piece,
                Ok(Err(e)) => ended = Some(Err(HttpError::Transport(e))),
                Err(RecvTimeoutError::Timeout) => return Ok(Some(Vec::new())),
                Err(RecvTimeoutError::Disconnected) => ended = Some(Ok(None)),
            }
        }
        while ended.is_none() && s.left.len() < max {
            match s.rx.try_recv() {
                Ok(Ok(piece)) => s.left.extend(piece),
                Ok(Err(e)) => ended = Some(Err(HttpError::Transport(e))),
                Err(_) => break,
            }
        }
        if !s.left.is_empty() {
            let take = max.min(s.left.len());
            return Ok(Some(s.left.drain(..take).collect()));
        }
        self.open.remove(&id);
        ended.unwrap_or(Ok(None))
    }

    /// Closes stream `id`; its reader stops at its next piece.
    pub fn close(&mut self, id: u32) {
        self.open.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::slow;

    fn get(port: u16) -> Request {
        Request {
            method: "GET".into(),
            url: format!("http://127.0.0.1:{port}/events"),
            headers: Vec::new(),
            body: None,
            timeout_ms: None,
        }
    }

    fn local(port: u16) -> Capabilities {
        Capabilities {
            local_network: vec![format!("127.0.0.1:{port}")],
            ..Capabilities::default()
        }
    }

    #[test]
    fn a_body_is_read_in_pieces_to_its_end() {
        let (port, server) = slow::serve(1, Duration::ZERO, b"0123456789");
        let mut s = Streams::default();
        let (id, status, _) = s
            .start(&HttpConfig::default(), &local(port), get(port))
            .unwrap();
        assert_eq!(status, 200);
        let mut got = Vec::new();
        while let Some(piece) = s.read(id, 4, Duration::from_secs(5)).unwrap() {
            assert!(piece.len() <= 4);
            got.extend(piece);
        }
        assert_eq!(got, b"0123456789");
        assert!(matches!(
            s.read(id, 4, Duration::ZERO),
            Err(HttpError::Transport(_))
        ));
        server.join().unwrap();
    }

    #[test]
    fn a_stream_is_refused_without_a_grant_and_past_the_cap() {
        let mut s = Streams::default();
        let mut other = get(1);
        other.url = "https://example.org/events".into();
        let denied = s.start(&HttpConfig::default(), &Capabilities::default(), other);
        assert!(matches!(denied, Err(HttpError::NotGranted(_))));
        s.readers.store(STREAMS_MAX, Ordering::SeqCst);
        let full = s.start(&HttpConfig::default(), &local(1), get(1));
        assert!(matches!(full, Err(HttpError::Transport(t)) if t == "too many streams"));
    }

    #[test]
    fn a_slow_body_answers_empty_within_the_wait() {
        let (port, server) = slow::serve(1, Duration::from_millis(400), b"late");
        let mut s = Streams::default();
        // The head is late too here, so open with a wait long enough for it.
        let (id, _, _) = s
            .start(&HttpConfig::default(), &local(port), get(port))
            .unwrap();
        let mut got = Vec::new();
        while let Some(piece) = s.read(id, 16, Duration::from_millis(50)).unwrap() {
            got.extend(piece);
        }
        assert_eq!(got, b"late");
        s.close(id);
        server.join().unwrap();
    }
}
