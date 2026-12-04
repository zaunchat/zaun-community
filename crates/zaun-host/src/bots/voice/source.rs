//! Where a bot's tracks come from: an `https://` Ogg Opus stream the host fetches under the
//! bot's grant (or `http://` to a `local_network` address) (opened by the player thread when the track starts), bytes the bot holds, or
//! Opus packets the bot pushes.

use std::io::{self, Read};
use std::sync::Arc;

use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use zaun_bot_runtime::http::{HttpError, HttpSource, http_source};
use zaun_bot_runtime::{Capabilities, HttpConfig};
use zaun_voice::{AudioResource, OPUS_PACKET_MAX, RangeSource};

/// Largest track fetched from a URL: about two hours of 128 kbit/s Opus.
pub(super) const URL_MAX_BYTES: u64 = 128 << 20;
/// Packets a pushed track buffers: 3 s of 20 ms packets.
pub(super) const PUSH_BUFFER: usize = 150;

/// A URL read by ranges: checked and resolved once, at most [`URL_MAX_BYTES`] in all.
struct UrlRange {
    url: String,
    http: Arc<HttpConfig>,
    caps: Capabilities,
    source: Option<HttpSource>,
}

fn http_error(e: &HttpError) -> io::Error {
    // The text names no URL or address (it reaches the bot's events).
    let what = match e {
        HttpError::NotGranted(_) => "the host is not in the bot's network grant",
        HttpError::RefusedAddress => "the host resolves to a private address",
        HttpError::InvalidUrl => "not an https:// URL or a granted local address",
        HttpError::Timeout => "the server did not answer in time",
        HttpError::TooLarge => "the file is too large",
        HttpError::Transport(_) => "the download failed",
    };
    io::Error::other(what)
}

impl RangeSource for UrlRange {
    fn open_at(&mut self, offset: u64) -> io::Result<Box<dyn Read + Send>> {
        if self.source.is_none() {
            let s = http_source(&self.http, &self.caps, &self.url, URL_MAX_BYTES)
                .map_err(|e| http_error(&e))?;
            self.source = Some(s);
        }
        match &mut self.source {
            Some(s) => s.open_at(offset).map_err(|e| http_error(&e)),
            None => Err(io::Error::other("the download failed")),
        }
    }

    fn size(&self) -> Option<u64> {
        self.source.as_ref().and_then(HttpSource::size)
    }

    fn seekable(&self) -> bool {
        self.source.as_ref().is_some_and(HttpSource::ranges)
    }
}

/// A track from a URL, fetched by the player thread when it starts (so a slow server delays
/// only its own track), checked again by the host when it opens.
pub(super) fn url(url: String, http: Arc<HttpConfig>, caps: Capabilities) -> AudioResource {
    AudioResource::file(Box::new(UrlRange {
        url,
        http,
        caps,
        source: None,
    }))
}

/// Bytes the bot holds, shared (a looped track is not copied).
struct Bytes(Arc<Vec<u8>>);

impl RangeSource for Bytes {
    fn open_at(&mut self, offset: u64) -> io::Result<Box<dyn Read + Send>> {
        let mut c = io::Cursor::new(Shared(Arc::clone(&self.0)));
        c.set_position(offset);
        Ok(Box::new(c))
    }

    fn size(&self) -> Option<u64> {
        u64::try_from(self.0.len()).ok()
    }

    fn seekable(&self) -> bool {
        true
    }
}

/// Shared bytes, read as a slice.
struct Shared(Arc<Vec<u8>>);

impl AsRef<[u8]> for Shared {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

/// A track from bytes the bot holds.
pub(super) fn ogg(bytes: Arc<Vec<u8>>) -> AudioResource {
    AudioResource::file(Box::new(Bytes(bytes)))
}

/// The bot's side of a pushed track.
pub(super) struct Pushed {
    tx: Sender<Vec<u8>>,
}

impl Pushed {
    /// A pushed track: the resource the player plays, and the bot's end.
    pub(super) fn new() -> (AudioResource, Self) {
        let (tx, rx): (Sender<Vec<u8>>, Receiver<Vec<u8>>) = bounded(PUSH_BUFFER);
        (AudioResource::opus_packets(rx), Self { tx })
    }

    /// Queues packets; returns the ms buffered, or `None` when the buffer is full (`BUSY`).
    /// Oversized packets are refused before anything is queued.
    pub(super) fn push(&self, packets: Vec<Vec<u8>>) -> Result<u32, &'static str> {
        if packets
            .iter()
            .any(|p| p.is_empty() || p.len() > OPUS_PACKET_MAX)
        {
            return Err("BAD_REQUEST");
        }
        // All or nothing: a write that does not fit queues none of its packets.
        let room = self.tx.capacity().unwrap_or(PUSH_BUFFER) - self.tx.len();
        if packets.len() > room {
            return Err("BUSY");
        }
        for p in packets {
            match self.tx.try_send(p) {
                Ok(()) => {}
                Err(TrySendError::Full(_)) => return Err("BUSY"),
                Err(TrySendError::Disconnected(_)) => return Err("CONFLICT"),
            }
        }
        Ok(self.buffered_ms())
    }

    /// Audio waiting, ms (packets counted as 20 ms, the usual frame).
    pub(super) fn buffered_ms(&self) -> u32 {
        let n = u32::try_from(self.tx.len()).unwrap_or(u32::MAX);
        n.saturating_mul(20)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pushed_track_buffers_three_seconds_then_says_busy() {
        let (_resource, pushed) = Pushed::new();
        let packet = vec![0xfc, 0, 1];
        assert_eq!(pushed.push(vec![packet.clone(); 50]), Ok(1_000));
        assert_eq!(pushed.push(vec![packet.clone(); 100]), Ok(3_000));
        assert_eq!(pushed.push(vec![packet]), Err("BUSY"));
        assert_eq!(pushed.push(vec![Vec::new()]), Err("BAD_REQUEST"));
        assert_eq!(
            pushed.push(vec![vec![0; OPUS_PACKET_MAX + 1]]),
            Err("BAD_REQUEST")
        );
    }

    #[test]
    fn url_errors_name_no_host_or_address() {
        for e in [
            HttpError::NotGranted("internal.example".into()),
            HttpError::Transport("10.0.0.1:443 refused".into()),
        ] {
            let text = http_error(&e).to_string();
            assert!(
                !text.contains("example") && !text.contains("10.0.0.1"),
                "{text}"
            );
        }
    }
}
