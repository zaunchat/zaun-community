//! The post-quantum state of each SimpleX connection, read from a closed store.
//!
//! `simplex_client::Client` exposes no PQ status (ADR-0017 asks for it). The crate's agent
//! records and ratchet are public modules, though, so a test can open a store that no client
//! holds and read each connection's double-ratchet KEM flags.

use std::path::Path;

use simplex_client::agent::records::{ConnRecord, conn_ids, conn_key, load, ratchet_key};
use simplex_client::ratchet::Ratchet;
use simplex_client::store::Store;

/// The `simplex-client` store file inside a store directory.
const STORE_FILE: &str = "chat.db";

/// One line per connection (agent status, its PQ support flag, the ratchet's KEM flags) and
/// whether its ratchet has the KEM on in both directions (`None`: no ratchet, an address).
pub fn connections(store_dir: &Path, key: &str) -> Vec<(String, Option<bool>)> {
    let mut store = Store::open(&store_dir.join(STORE_FILE), key).unwrap();
    let mut out = Vec::new();
    for id in conn_ids(&mut store).unwrap() {
        let conn: Option<ConnRecord> = load(&mut store, &conn_key(id)).unwrap();
        let Some(conn) = conn else { continue };
        let ratchet: Option<Ratchet> = load(&mut store, &ratchet_key(id)).unwrap();
        let on = ratchet
            .as_ref()
            .map(|r| r.pq_enabled().0 && r.pq_sending().0 && r.pq_receiving().0);
        let kem = ratchet.map_or_else(
            || "no ratchet".to_owned(),
            |r| {
                format!(
                    "ratchet support_kem={} enable_kem={} snd_kem={} rcv_kem={}",
                    r.pq_support().0,
                    r.pq_enabled().0,
                    r.pq_sending().0,
                    r.pq_receiving().0
                )
            },
        );
        let line = format!(
            "conn {}: {:?}, conn.pq={}, {kem}",
            id.0, conn.status, conn.pq
        );
        out.push((line, on));
    }
    out
}
