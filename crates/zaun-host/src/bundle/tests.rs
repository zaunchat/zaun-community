use std::io;
use std::path::Path;

use zaun_community_engine::export::{Record, RecordSink, RecordSource};

use super::format::{HEADER_LEN, NONCE_LEN, TAG_LEN, header, parse_header};
use super::{BundleError, Costs, DEFAULT_COSTS, Opener, Sealer};

/// Cheap costs for tests (still within what a reader accepts).
const TEST: Costs = Costs {
    m_cost_kib: 19 * 1024,
    t_cost: 2,
    p_cost: 1,
};
const PASS: &[u8] = b"correct horse battery staple";

fn write(path: &Path, chunks: &[&[u8]], manifest: &[u8]) {
    let mut s = Sealer::create(path, PASS, TEST).unwrap();
    for c in chunks {
        s.chunk(c).unwrap();
    }
    s.manifest(manifest).unwrap();
}

fn read_all(path: &Path, pass: &[u8]) -> io::Result<Vec<Record>> {
    let mut o = Opener::open(path, pass).map_err(io::Error::other)?;
    let mut out = Vec::new();
    while let Some(r) = o.next_record()? {
        out.push(r);
    }
    Ok(out)
}

#[test]
fn records_round_trip_and_rewind() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("b.zaun-export");
    write(&path, &[b"one", b"two"], b"manifest");
    let want = vec![
        Record::Chunk(b"one".to_vec()),
        Record::Chunk(b"two".to_vec()),
        Record::Manifest(b"manifest".to_vec()),
    ];
    assert_eq!(read_all(&path, PASS).unwrap(), want);
    let mut o = Opener::open(&path, PASS).unwrap();
    o.next_record().unwrap();
    o.rewind().unwrap();
    assert_eq!(o.next_record().unwrap(), Some(want[0].clone()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    // Never overwrites.
    assert!(Sealer::create(&path, PASS, TEST).is_err());
}

#[test]
fn the_plaintext_is_not_in_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("b");
    write(&path, &[b"a very recognisable message"], b"m");
    let raw = std::fs::read(&path).unwrap();
    assert!(!raw.windows(11).any(|w| w == b"recognisabl"));
}

#[test]
fn a_wrong_passphrase_a_flipped_bit_a_cut_or_a_reorder_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("b");
    write(&path, &[b"one", b"two"], b"manifest");
    assert!(read_all(&path, b"another passphrase, long enough").is_err());
    let raw = std::fs::read(&path).unwrap();
    let record = 4 + NONCE_LEN + 3 + TAG_LEN;
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("flipped", {
            let mut b = raw.clone();
            b[HEADER_LEN + 4 + NONCE_LEN] ^= 1;
            b
        }),
        ("header salt", {
            let mut b = raw.clone();
            b[30] ^= 1;
            b
        }),
        (
            "cut before the manifest",
            raw[..HEADER_LEN + 2 * record].to_vec(),
        ),
        ("cut inside a record", raw[..raw.len() - 3].to_vec()),
        ("swapped", {
            let mut b = raw[..HEADER_LEN].to_vec();
            b.extend_from_slice(&raw[HEADER_LEN + record..HEADER_LEN + 2 * record]);
            b.extend_from_slice(&raw[HEADER_LEN..HEADER_LEN + record]);
            b.extend_from_slice(&raw[HEADER_LEN + 2 * record..]);
            b
        }),
        ("appended", {
            let mut b = raw.clone();
            b.extend_from_slice(&raw[HEADER_LEN..HEADER_LEN + record]);
            b
        }),
    ];
    for (what, bytes) in cases {
        let p = dir.path().join(what);
        std::fs::write(&p, bytes).unwrap();
        assert!(read_all(&p, PASS).is_err(), "{what} was accepted");
    }
}

#[test]
fn short_passphrases_and_extreme_costs_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        Sealer::create(&dir.path().join("x"), b"short", TEST),
        Err(BundleError::WeakPassphrase)
    ));
    let mut h = [0u8; HEADER_LEN];
    h.copy_from_slice(&header(
        Costs {
            m_cost_kib: u32::MAX,
            ..TEST
        },
        &[0; 16],
    ));
    assert!(parse_header(&h).is_none());
    assert!(DEFAULT_COSTS.acceptable());
}
