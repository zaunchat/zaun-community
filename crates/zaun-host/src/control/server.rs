//! The control socket listener: a thread answering one request per connection.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use serde_json::{Value, json};

use super::{BotControl, BotRequest, MAX_LINE};
use crate::error::HostError;
use crate::log::Logger;

/// How long one client may take to send its request.
const READ_TIMEOUT: Duration = Duration::from_secs(10);

fn io(path: &Path, source: std::io::Error) -> HostError {
    HostError::Io {
        path: path.to_owned(),
        source,
    }
}

/// The listening socket and its thread; stops and removes the socket file when dropped.
#[derive(Debug)]
pub struct ControlServer {
    path: PathBuf,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl ControlServer {
    /// Listens on `path` (replacing a stale socket, never another kind of file), mode 0600,
    /// and answers through `control` on a thread of its own, only to clients of the host's
    /// own user or root (`SO_PEERCRED`).
    ///
    /// The socket is bound inside a fresh 0700 directory, narrowed to 0600 there and only then
    /// renamed to `path`, so it is never reachable with a wider mode.
    ///
    /// # Errors
    /// [`HostError::Io`] when the socket cannot be created; [`HostError::Thread`].
    pub fn start(
        path: &Path,
        control: Arc<dyn BotControl>,
        log: Logger,
    ) -> Result<Self, HostError> {
        match std::fs::symlink_metadata(path) {
            Ok(m) if m.file_type().is_socket() => {
                std::fs::remove_file(path).map_err(|e| io(path, e))?;
            }
            Ok(_) => {
                return Err(HostError::Invalid(
                    "control.sock exists and is not a socket",
                ));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io(path, e)),
        }
        let listener = bind_private(path)?;
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("zaun-control".to_owned())
            .spawn(move || serve(&listener, &*control, &flag, log))
            .map_err(HostError::Thread)?;
        Ok(Self {
            path: path.to_owned(),
            stop,
            thread: Some(thread),
        })
    }

    /// Stops listening and removes the socket. Idempotent.
    pub fn stop(&mut self) {
        let Some(thread) = self.thread.take() else {
            return;
        };
        self.stop.store(true, Ordering::SeqCst);
        // Wake the blocking accept; it sees the flag and returns.
        drop(UnixStream::connect(&self.path));
        let _ = thread.join();
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Drop for ControlServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Binds a socket at `path` that is 0600 from the moment it is reachable there.
fn bind_private(path: &Path) -> Result<UnixListener, HostError> {
    use std::os::unix::fs::DirBuilderExt;
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let mut tag = [0u8; 8];
    getrandom::fill(&mut tag).map_err(|_| HostError::Invalid("random number generator"))?;
    let hex: String = tag.iter().map(|b| format!("{b:02x}")).collect();
    let staging = parent.join(format!(".control-{hex}"));
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&staging)
        .map_err(|e| io(&staging, e))?;
    let inner = staging.join("sock");
    let bound = UnixListener::bind(&inner)
        .map_err(|e| io(&inner, e))
        .and_then(|l| {
            std::fs::set_permissions(&inner, std::fs::Permissions::from_mode(0o600))
                .map_err(|e| io(&inner, e))?;
            std::fs::rename(&inner, path).map_err(|e| io(path, e))?;
            Ok(l)
        });
    let _ = std::fs::remove_file(&inner);
    let _ = std::fs::remove_dir(&staging);
    bound
}

/// Whether a client running as `peer` may use the socket: the host's own user, or root.
pub(super) fn peer_allowed(peer: u32, own: u32) -> bool {
    peer == own || peer == 0
}

/// The client's user id, from `SO_PEERCRED`.
fn peer_uid(stream: &UnixStream) -> std::io::Result<u32> {
    rustix::net::sockopt::socket_peercred(stream)
        .map(|c| c.uid.as_raw())
        .map_err(std::io::Error::from)
}

fn serve(listener: &UnixListener, control: &dyn BotControl, stop: &AtomicBool, log: Logger) {
    let own = rustix::process::geteuid().as_raw();
    for stream in listener.incoming() {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        match stream {
            Ok(stream) => {
                match peer_uid(&stream) {
                    Ok(uid) if peer_allowed(uid, own) => {}
                    Ok(uid) => {
                        log.warn(format_args!("control: refused a client of user {uid}"));
                        continue;
                    }
                    Err(e) => {
                        log.warn(format_args!("control: no peer credentials: {}", e.kind()));
                        continue;
                    }
                }
                if let Err(e) = answer(stream, control) {
                    log.debug(format_args!("control: request not answered: {}", e.kind()));
                }
            }
            Err(e) => log.warn(format_args!("control: accept failed: {}", e.kind())),
        }
    }
}

fn answer(stream: UnixStream, control: &dyn BotControl) -> std::io::Result<()> {
    stream.set_read_timeout(Some(READ_TIMEOUT))?;
    let mut line = String::new();
    BufReader::new((&stream).take(MAX_LINE)).read_line(&mut line)?;
    let reply: Value = match serde_json::from_str::<BotRequest>(line.trim_end()) {
        Ok(request) => control.handle(request),
        Err(e) => json!({ "error": format!("bad request: {}", category(&e)) }),
    };
    let mut out = reply.to_string();
    out.push('\n');
    (&stream).write_all(out.as_bytes())
}

/// The kind of a malformed request, without echoing any of it.
fn category(e: &serde_json::Error) -> &'static str {
    match e.classify() {
        serde_json::error::Category::Io => "io",
        serde_json::error::Category::Syntax => "syntax",
        serde_json::error::Category::Data => "unknown op or missing field",
        serde_json::error::Category::Eof => "truncated",
    }
}
