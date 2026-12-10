//! One participant: a `simplex_client::Client` on its own store and the local relay only,
//! a reader thread stamping arrivals, and a protocol `Session` to the host.

use std::fs::OpenOptions;
use std::path::PathBuf;
use std::thread::JoinHandle;

use crossbeam_channel::{Receiver, unbounded};
use simplex_client::types::model::UploadState;
use simplex_client::{Client, Event, types};
use zaun_community_protocol::client::{ClientEvent, Session};
use zaun_host::transport::{TransportEvent, classify, wire};

use super::{now_ms, pause};

/// The store passphrase of every test participant (test stores only).
pub const STORE_KEY: &str = "live-e2e-test-only";

/// A participant and everything it saw, stamped with arrival time (ms).
pub struct Peer {
    pub name: &'static str,
    pub dir: PathBuf,
    smp: String,
    /// The file server, when attachments are tested.
    xftp: Option<String>,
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
    /// File offers, arrivals and ended sends on the host connection.
    pub files: Vec<(u64, TransportEvent)>,
    /// What became of the files this participant put up once (`UploadFile`), released
    /// descriptions included (the host's own classifier drops those).
    pub uploads: Receiver<(String, UploadState)>,
    /// How far this participant's clock is off (ms, either way): every time the session is
    /// given is shifted by it, as on a device whose clock is wrong.
    pub skew_ms: i64,
}

/// A started client, its classified events, its upload results and its reader thread.
type Opened = (
    Client,
    Receiver<(u64, TransportEvent)>,
    Receiver<(String, UploadState)>,
    JoinHandle<()>,
);

fn open(name: &str, dir: &PathBuf, smp: &str, xftp: Option<&str>) -> Opened {
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.with_extension("simplex.log"))
        .unwrap();
    let mut builder = Client::builder(dir)
        .name(name)
        .key(STORE_KEY)
        .data_tag(wire::DATA_TAG)
        .relay(smp)
        .log(log);
    if let Some(x) = xftp {
        builder = builder.relay(x);
    }
    let client = builder.start().unwrap();
    let (tx, rx) = unbounded();
    let (up_tx, up_rx) = unbounded();
    let events = client.events();
    let reader = std::thread::spawn(move || {
        for event in events {
            if let Event::Raw(types::Event::Upload { name, state }) = &event {
                let _ = up_tx.send((name.clone(), state.clone()));
            }
            if tx.send((now_ms(), classify(event))).is_err() {
                return;
            }
        }
    });
    (client, rx, up_rx, reader)
}

impl Peer {
    /// Starts the client in `dir` (only `smp` as relay) with `session` not yet used.
    pub fn start(name: &'static str, dir: PathBuf, smp: &str, session: Session) -> Self {
        Self::start_with(name, dir, smp, None, session)
    }

    /// [`Peer::start`], with `xftp` as the file server too when given.
    pub fn start_with(
        name: &'static str,
        dir: PathBuf,
        smp: &str,
        xftp: Option<&str>,
        session: Session,
    ) -> Self {
        let (client, rx, uploads, reader) = open(name, &dir, smp, xftp);
        Self {
            name,
            dir,
            smp: smp.to_owned(),
            xftp: xftp.map(str::to_owned),
            client,
            rx,
            reader: Some(reader),
            friend: -1,
            session,
            inbox: Vec::new(),
            raw_in: Vec::new(),
            raw_out: Vec::new(),
            files: Vec::new(),
            uploads,
            skew_ms: 0,
        }
    }

    /// The time on this participant's clock (wall clock plus [`Peer::skew_ms`]).
    pub fn now(&self) -> u64 {
        now_ms().saturating_add_signed(self.skew_ms)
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
        let (client, rx, uploads, reader) =
            open(self.name, &self.dir, &self.smp, self.xftp.as_deref());
        let friends = client.friends();
        let host = friends.iter().find(|f| f.id() == self.friend);
        assert!(
            host.is_some_and(|f| f.ready()),
            "{}: host friend gone",
            self.name
        );
        (self.client, self.rx, self.uploads, self.reader) = (client, rx, uploads, Some(reader));
    }

    /// Sends every queued session text; returns them with the send time.
    pub fn flush(&mut self) -> (u64, Vec<String>) {
        let now = self.now();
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
            match event {
                TransportEvent::Frame(id, text) if id == self.friend => {
                    let at = at.saturating_add_signed(self.skew_ms);
                    for e in self.session.receive(&text, at) {
                        self.inbox.push((at, e));
                    }
                    self.raw_in.push((at, text));
                }
                TransportEvent::FileOffered { friend, .. }
                | TransportEvent::FileArrived { friend, .. }
                | TransportEvent::FileFailed { friend, .. }
                | TransportEvent::FileSendEnded { friend, .. }
                    if friend == self.friend =>
                {
                    self.files.push((at, event));
                }
                _ => {}
            }
        }
        let now = self.now();
        for e in self.session.poll_timeouts(now) {
            self.inbox.push((now, e));
        }
        self.flush();
    }
}
