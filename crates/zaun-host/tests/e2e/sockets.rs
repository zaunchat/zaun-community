//! Which remote addresses a process's sockets talk to (Linux `/proc`), to prove at run time
//! that no client reached anything but the local relay.

use std::collections::BTreeSet;

/// Socket inodes `pid` holds open.
fn inodes(pid: u32) -> BTreeSet<String> {
    let Ok(dir) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
        return BTreeSet::new();
    };
    dir.filter_map(Result::ok)
        .filter_map(|e| std::fs::read_link(e.path()).ok())
        .filter_map(|l| {
            let l = l.to_string_lossy().into_owned();
            l.strip_prefix("socket:[")?
                .strip_suffix(']')
                .map(str::to_owned)
        })
        .collect()
}

/// `/proc/net` hex `ADDR:PORT` as text; IPv4 words are little-endian.
fn decode(hex: &str) -> String {
    let (addr, port) = hex.split_once(':').unwrap_or((hex, "0"));
    let port = u16::from_str_radix(port, 16).unwrap_or(0);
    let words: Vec<u32> = (0..addr.len() / 8)
        .filter_map(|i| u32::from_str_radix(&addr[i * 8..i * 8 + 8], 16).ok())
        .map(u32::swap_bytes)
        .collect();
    let ip = match words.as_slice() {
        [v4] => std::net::Ipv4Addr::from(*v4).to_string(),
        [a, b, c, d] => std::net::Ipv6Addr::from(
            (u128::from(*a) << 96)
                | (u128::from(*b) << 64)
                | (u128::from(*c) << 32)
                | u128::from(*d),
        )
        .to_string(),
        _ => addr.to_owned(),
    };
    format!("{ip}:{port}")
}

/// The remote end of every connected TCP or UDP socket of `pid`.
pub fn remotes(pid: u32) -> Vec<String> {
    let mine = inodes(pid);
    let mut out = Vec::new();
    for table in ["tcp", "tcp6", "udp", "udp6"] {
        let text = std::fs::read_to_string(format!("/proc/{pid}/net/{table}")).unwrap_or_default();
        for line in text.lines().skip(1) {
            let f: Vec<&str> = line.split_whitespace().collect();
            let (Some(rem), Some(inode)) = (f.get(2), f.get(9)) else {
                continue;
            };
            if mine.contains(*inode) && !rem.chars().all(|c| c == '0' || c == ':') {
                out.push(format!("{table} {}", decode(rem)));
            }
        }
    }
    out
}

/// Whether a remote from [`remotes`] is on this machine's loopback.
pub fn is_loopback(remote: &str) -> bool {
    let addr = remote.split_once(' ').map_or(remote, |(_, a)| a);
    ["127.0.0.1:", "::1:", "::ffff:127.0.0.1:"]
        .iter()
        .any(|p| addr.starts_with(p))
}

/// Asserts every socket of `pids` talks to loopback; returns each distinct remote with how
/// many sockets reach it.
pub fn assert_local(pids: &[u32], when: &str) -> std::collections::BTreeMap<String, usize> {
    let all: Vec<String> = pids.iter().flat_map(|p| remotes(*p)).collect();
    let foreign: Vec<&String> = all.iter().filter(|r| !is_loopback(r)).collect();
    assert!(foreign.is_empty(), "{when}: non-local sockets {foreign:?}");
    assert!(!all.is_empty(), "{when}: no sockets seen");
    let mut counts = std::collections::BTreeMap::new();
    for r in all {
        *counts.entry(r).or_insert(0) += 1;
    }
    counts
}
