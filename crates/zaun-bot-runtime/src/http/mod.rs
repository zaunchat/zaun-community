//! Outbound HTTPS for bots (ADR-0019 §2): only to granted hosts, only to public addresses,
//! connecting to the very addresses that were checked, with no redirects.

pub mod addr;
mod config;
mod error;
mod range;
mod request;
mod stream;
mod streamed;
mod target;

pub use config::HttpConfig;
pub use error::HttpError;
pub use range::{HttpSource, http_source};
pub use request::{Request, Response, fetch};
pub use stream::open_stream;
pub use streamed::{READ_MAX, STREAMS_MAX, Streams, WAIT_MAX};
pub(crate) use target::{Target, agent};

/// A local server that waits before it answers, for the timeout tests.
#[cfg(test)]
pub(crate) mod slow {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread::JoinHandle;
    use std::time::Duration;

    /// Serves up to `n` connections, each answered with `body` after `delay`, and the
    /// request heads it read. Partial content (206) when the request asked for a range.
    pub(crate) fn serve(
        n: usize,
        delay: Duration,
        body: &'static [u8],
    ) -> (u16, JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let mut heads = Vec::new();
            for _ in 0..n {
                let Ok((mut s, _)) = listener.accept() else {
                    break;
                };
                let mut buf = [0u8; 2048];
                let read = s.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..read]).into_owned();
                std::thread::sleep(delay);
                let range = head
                    .lines()
                    .find_map(|l| {
                        l.strip_prefix("Range: bytes=")
                            .or_else(|| l.strip_prefix("range: bytes="))
                    })
                    .and_then(|r| r.trim_end_matches('-').parse::<usize>().ok());
                let answer = match range {
                    Some(from) => {
                        let part = &body[from.min(body.len())..];
                        let mut a = format!(
                            "HTTP/1.1 206 Partial Content\r\ncontent-length: {}\r\ncontent-range: bytes {from}-{}/{}\r\nconnection: close\r\n\r\n",
                            part.len(),
                            body.len().saturating_sub(1),
                            body.len()
                        )
                        .into_bytes();
                        a.extend_from_slice(part);
                        a
                    }
                    None => {
                        let mut a = format!(
                            "HTTP/1.1 200 OK\r\ncontent-length: {}\r\naccept-ranges: bytes\r\nconnection: close\r\n\r\n",
                            body.len()
                        )
                        .into_bytes();
                        a.extend_from_slice(body);
                        a
                    }
                };
                // The client may have given up already.
                drop(s.write_all(&answer));
                heads.push(head);
            }
            heads
        });
        (port, server)
    }
}
