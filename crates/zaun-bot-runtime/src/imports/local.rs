//! Imports served by the runtime itself: `storage`, `http`, `timers`, `log`.

use crate::prelude::*;

use std::sync::Arc;
use std::time::Duration;

use crate::bindings::zaun::bot::http::{self, HttpError, Request, Response};
use crate::bindings::zaun::bot::log::{self, Level};
use crate::bindings::zaun::bot::{storage, timers};
use crate::http::{HttpError as E, Request as Req, fetch};
use crate::kv::{KvError, LIST_MAX};
use crate::link::{host_error, not_granted};
use crate::report::LogLevel;
use crate::state::TimerCmd;

/// Timer requests one call may make (the supervisor also caps the timers it keeps).
const TIMER_REQUESTS_PER_CALL: usize = 100;

fn kv_error(e: KvError) -> HostError {
    match e {
        KvError::QuotaExceeded => host_error("QUOTA_EXCEEDED", None),
        KvError::InvalidKey => host_error("BAD_REQUEST", Some("key")),
        KvError::Sqlite(_) | KvError::File(_) => host_error("INTERNAL", Some("storage")),
    }
}

impl State {
    fn kv(&mut self) -> Result<&mut crate::kv::Kv, HostError> {
        if self.kv.is_none() {
            return Err(self.refuse("storage"));
        }
        self.kv.as_mut().ok_or_else(|| not_granted("storage"))
    }
}

impl storage::Host for State {
    fn get(&mut self, key: String) -> Result<Option<Vec<u8>>, HostError> {
        self.kv()?.get(&key).map_err(kv_error)
    }

    fn set(&mut self, key: String, value: Vec<u8>) -> Result<(), HostError> {
        self.kv()?.set(&key, &value).map_err(kv_error)
    }

    fn delete(&mut self, key: String) -> Result<(), HostError> {
        self.kv()?.delete(&key).map_err(kv_error)
    }

    fn list_keys(
        &mut self,
        prefix: String,
        after: Option<String>,
        limit: u32,
    ) -> Result<Vec<String>, HostError> {
        self.kv()?
            .list_keys(&prefix, after.as_deref(), limit.min(LIST_MAX))
            .map_err(kv_error)
    }
}

impl http::Host for State {
    fn fetch(&mut self, req: Request) -> Result<Response, HttpError> {
        let request = Req {
            method: req.method,
            url: req.url,
            headers: req.headers,
            body: req.body,
            timeout_ms: req.timeout_ms,
        };
        let config = Arc::clone(&self.http);
        let start = crate::clock::now();
        let answer = fetch(&config, &self.grants.capabilities, request);
        self.waited_since(start);
        match answer {
            Ok(r) => Ok(Response {
                status: r.status,
                headers: r.headers,
                body: r.body,
            }),
            Err(E::NotGranted(h)) => {
                self.log
                    .refused(&format!("network host {h} is not granted"));
                Err(HttpError::NotGranted(h))
            }
            Err(E::RefusedAddress) => Err(HttpError::RefusedAddress),
            Err(E::InvalidUrl) => Err(HttpError::InvalidUrl),
            Err(E::Timeout) => Err(HttpError::Timeout),
            Err(E::TooLarge) => Err(HttpError::TooLarge),
            Err(E::Transport(t)) => Err(HttpError::Transport(t)),
        }
    }
}

impl State {
    fn timer(&mut self, ms: u64, every: bool, tag: String) -> Result<u64, HostError> {
        if !self.grants.capabilities.timers {
            return Err(self.refuse("timers"));
        }
        if every && ms < 1_000 {
            return Err(host_error("BAD_REQUEST", Some("every")));
        }
        if self.timers.len() >= TIMER_REQUESTS_PER_CALL {
            return Err(host_error("CONFLICT", Some("limit_reached")));
        }
        self.next_timer += 1;
        let id = self.next_timer;
        let after = Duration::from_millis(ms);
        self.timers.push(TimerCmd::Add {
            id,
            after,
            every: every.then_some(after),
            tag,
        });
        Ok(id)
    }
}

impl timers::Host for State {
    fn after(&mut self, ms: u64, tag: String) -> Result<u64, HostError> {
        self.timer(ms, false, tag)
    }

    fn every(&mut self, ms: u64, tag: String) -> Result<u64, HostError> {
        self.timer(ms, true, tag)
    }

    fn cancel(&mut self, id: u64) {
        self.timers.push(TimerCmd::Cancel(id));
    }
}

impl log::Host for State {
    fn write(&mut self, level: Level, message: String) {
        let level = match level {
            Level::Trace => LogLevel::Trace,
            Level::Debug => LogLevel::Debug,
            Level::Info => LogLevel::Info,
            Level::Warn => LogLevel::Warn,
            Level::Error => LogLevel::Error,
        };
        self.log.line(level, &message);
    }
}
