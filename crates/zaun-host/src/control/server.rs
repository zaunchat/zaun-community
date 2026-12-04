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
    /// and answers through `control` on a thread of its own.
    ///
    /// The socket is created with the process umask before its mode is narrowed; the data
    /// directory's 0700 mode keeps anyone else from reaching it in between.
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
        let listener = UnixListener::bind(path).map_err(|e| io(path, e))?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| io(path, e))?;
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

fn serve(listener: &UnixListener, control: &dyn BotControl, stop: &AtomicBool, log: Logger) {
    for stream in listener.incoming() {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        match stream {
            Ok(stream) => {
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
