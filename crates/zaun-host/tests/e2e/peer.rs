//! One participant: a `simplex_client::Client` on its own store and the local relay only,
//! a reader thread stamping arrivals, and a protocol `Session` to the host.

use std::fs::OpenOptions;
use std::path::PathBuf;
use std::thread::JoinHandle;

use crossbeam_channel::{Receiver, unbounded};
use simplex_client::Client;
use zaun_community_protocol::client::{ClientEvent, Session};
use zaun_host::transport::{TransportEvent, classify, wire};

use super::{now_ms, pause};

/// The store passphrase of every test participant (test stores only).
pub const STORE_KEY: &str = "live-e2e-test-only";

/// A participant and everything it saw, stamped with arrival time (ms).
pub struct Peer {
    pub name: &'static str,
    dir: PathBuf,
    smp: String,
    pub client: Client,
    rx: Receiver<(u64, TransportEvent)>,
    reader: Option<JoinHandle<()>>,
    /// The friend id of the host connection.
    pub friend: i64,
    pub session: Session,
    /// Session outcomes with the arrival time of the text that produced them.
    pub inbox: Vec<(u64, ClientEvent)>,
    /// Every transport text received from the host.
    pub raw_in: Vec<(u64, String)>,
    /// Every transport text sent to the host.
    pub raw_out: Vec<(u64, String)>,
}

fn open(
    name: &str,
    dir: &PathBuf,
    smp: &str,
) -> (Client, Receiver<(u64, TransportEvent)>, JoinHandle<()>) {
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.with_extension("simplex.log"))
        .unwrap();
    let client = Client::builder(dir)
        .name(name)
        .key(STORE_KEY)
        .data_tag(wire::DATA_TAG)
        .relay(smp)
        .log(log)
        .start()
        .unwrap();
    let (tx, rx) = unbounded();
    let events = client.events();
    let reader = std::thread::spawn(move || {
        for event in events {
            if tx.send((now_ms(), classify(event))).is_err() {
                return;
            }
        }
    });
    (client, rx, reader)
}

impl Peer {
    /// Starts the client in `dir` (only `smp` as relay) with `session` not yet used.
    pub fn start(name: &'static str, dir: PathBuf, smp: &str, session: Session) -> Self {
        let (client, rx, reader) = open(name, &dir, smp);
        Self {
            name,
            dir,
            smp: smp.to_owned(),
            client,
            rx,
            reader: Some(reader),
            friend: -1,
            session,
            inbox: Vec::new(),
            raw_in: Vec::new(),
            raw_out: Vec::new(),
        }
    }

    /// Connects to `address` and waits (≤ 90 s) until the host accepted: returns the ms taken.
    pub fn connect(&mut self, address: &str) -> u64 {
        let t0 = now_ms();
        self.client.connect(address).unwrap();
        while now_ms() < t0 + 90_000 {
            if let Ok((_, TransportEvent::Opened(id, _))) = self.rx.try_recv() {
                self.friend = id;
                return now_ms() - t0;
            }
            pause();
        }
        panic!("{}: the host did not accept within 90 s", self.name);
    }

    /// Closes the client (store saved); the session stays, as an app keeps it on disk.
    pub fn go_offline(&mut self) {
        self.client.close();
        if let Some(r) = self.reader.take() {
            r.join().unwrap();
        }
    }

    /// Reopens the same store. The client announces no `FriendAdd` for an existing friend:
    /// the host friend is found in its chat list.
    pub fn come_back(&mut self) {
        let (client, rx, reader) = open(self.name, &self.dir, &self.smp);
        let friends = client.friends();
        let host = friends.iter().find(|f| f.id() == self.friend);
        assert!(
            host.is_some_and(|f| f.ready()),
            "{}: host friend gone",
            self.name
        );
        (self.client, self.rx, self.reader) = (client, rx, Some(reader));
    }

    /// Sends every queued session text; returns them with the send time.
    pub fn flush(&mut self) -> (u64, Vec<String>) {
        let now = now_ms();
        let texts = self.session.drain_transmit();
        for text in &texts {
            self.send_raw(text);
            self.raw_out.push((now, text.clone()));
        }
        (now, texts)
    }

    /// Sends one text to the host as is, outside the session.
    pub fn send_raw(&self, text: &str) {
        wire::send_frame(&self.client, self.friend, text).unwrap();
    }

    /// Feeds arrived texts to the session, drives its timers and sends what it queued.
    pub fn pump(&mut self) {
        while let Ok((at, event)) = self.rx.try_recv() {
            if let TransportEvent::Frame(id, text) = event
                && id == self.friend
            {
                for e in self.session.receive(&text, at) {
                    self.inbox.push((at, e));
                }
                self.raw_in.push((at, text));
            }
        }
        let now = now_ms();
        for e in self.session.poll_timeouts(now) {
            self.inbox.push((now, e));
        }
        self.flush();
    }
}
