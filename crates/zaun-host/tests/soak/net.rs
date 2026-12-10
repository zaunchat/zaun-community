//! A TCP forwarder in front of the local smp-server, one per participant, so the soak can cut
//! one participant's network (or everyone's) and bring it back. SMP names its server by key
//! fingerprint, so the same relay behind another port is the same relay to the clients.

use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// One forwarder: `127.0.0.1:port` → the relay.
#[derive(Clone)]
pub struct Proxy {
    pub port: u16,
    down: Arc<AtomicBool>,
    open: Arc<Mutex<Vec<(u64, TcpStream)>>>,
    /// Connections accepted (a measure of reconnects).
    pub accepted: Arc<AtomicU64>,
}

fn pipe(mut from: TcpStream, mut to: TcpStream) {
    let mut buf = vec![0u8; 32 * 1024];
    loop {
        match from.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if to.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
        }
    }
    let _ = to.shutdown(Shutdown::Write);
    let _ = from.shutdown(Shutdown::Read);
}

impl Proxy {
    /// Listens on a free loopback port and forwards to `target`.
    pub fn start(target: SocketAddr) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let proxy = Self {
            port,
            down: Arc::default(),
            open: Arc::default(),
            accepted: Arc::default(),
        };
        let p = proxy.clone();
        std::thread::spawn(move || {
            let next = AtomicU64::new(1);
            for client in listener.incoming() {
                let Ok(client) = client else { continue };
                if p.down.load(Ordering::SeqCst) {
                    let _ = client.shutdown(Shutdown::Both);
                    continue;
                }
                let Ok(server) = TcpStream::connect_timeout(&target, Duration::from_secs(5)) else {
                    let _ = client.shutdown(Shutdown::Both);
                    continue;
                };
                p.accepted.fetch_add(1, Ordering::Relaxed);
                let _ = client.set_nodelay(true);
                let _ = server.set_nodelay(true);
                let id = next.fetch_add(1, Ordering::Relaxed);
                {
                    let mut open = p.open.lock().unwrap();
                    open.push((id, client.try_clone().unwrap()));
                    open.push((id, server.try_clone().unwrap()));
                }
                let (c2, s2) = (client.try_clone().unwrap(), server.try_clone().unwrap());
                let open = Arc::clone(&p.open);
                std::thread::spawn(move || {
                    let up = std::thread::spawn(move || pipe(c2, s2));
                    pipe(server, client);
                    let _ = up.join();
                    open.lock().unwrap().retain(|(i, _)| *i != id);
                });
            }
        });
        proxy
    }

    /// Drops every open connection and refuses new ones until [`Proxy::restore`].
    pub fn cut(&self) {
        self.down.store(true, Ordering::SeqCst);
        for (_, s) in self.open.lock().unwrap().iter() {
            let _ = s.shutdown(Shutdown::Both);
        }
    }

    /// Drops every open connection once (a reset), still accepting new ones.
    pub fn reset(&self) {
        for (_, s) in self.open.lock().unwrap().iter() {
            let _ = s.shutdown(Shutdown::Both);
        }
    }

    pub fn restore(&self) {
        self.down.store(false, Ordering::SeqCst);
    }

    /// The relay's address with this forwarder's port.
    pub fn address(&self, relay: &str) -> String {
        let (head, _) = relay.rsplit_once(':').unwrap();
        format!("{head}:{}", self.port)
    }
}

/// The socket address of `smp://FP@127.0.0.1:PORT`.
pub fn relay_socket(relay: &str) -> SocketAddr {
    let host = relay.rsplit_once('@').unwrap().1;
    host.parse().unwrap()
}
