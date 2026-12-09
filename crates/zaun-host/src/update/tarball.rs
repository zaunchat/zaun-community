//! The one file an update takes from a release tarball: `<dir>/zaun-host`, out of the gzip'd
//! ustar archive `docker.yml` packs (`tar -czf`). Only regular files are looked at, and only
//! the first `zaun-host` one level down; nothing else is written anywhere.

use std::io::Read;

use flate2::read::GzDecoder;

use super::UpdateError;

/// Largest binary taken (0.8.1's is about 45 MiB).
pub const MAX_BINARY: u64 = 256 * 1024 * 1024;
const BLOCK: usize = 512;

fn bad(why: impl Into<String>) -> UpdateError {
    UpdateError::Tarball(why.into())
}

/// The bytes of `<dir>/zaun-host` in the gzip-compressed tar `gz`.
///
/// # Errors
/// [`UpdateError::Tarball`] when it is not a gzip'd tar, has no such file, or the file is
/// larger than [`MAX_BINARY`].
pub fn binary(gz: &[u8]) -> Result<Vec<u8>, UpdateError> {
    let mut tar = GzDecoder::new(gz);
    let mut header = [0u8; BLOCK];
    loop {
        if read_block(&mut tar, &mut header)?.is_none() || header.iter().all(|&b| b == 0) {
            return Err(bad("no zaun-host binary in it"));
        }
        if !checksum_ok(&header) {
            return Err(bad("a header's checksum is wrong"));
        }
        let size = octal(&header[124..136]).ok_or_else(|| bad("a header's size"))?;
        let kind = header[156];
        let name = name(&header);
        let wanted = matches!(kind, b'0' | 0)
            && name
                .split_once('/')
                .is_some_and(|(dir, file)| !dir.is_empty() && file == "zaun-host");
        if wanted {
            if size > MAX_BINARY {
                return Err(bad(format!("zaun-host is {size} bytes")));
            }
            let len = usize::try_from(size).map_err(|_| bad("size"))?;
            let mut body = vec![0u8; len];
            tar.read_exact(&mut body)
                .map_err(|e| bad(format!("zaun-host is cut short: {e}")))?;
            return Ok(body);
        }
        // Skip this entry's data, padded to whole blocks.
        let padded = size.div_ceil(BLOCK as u64) * BLOCK as u64;
        let skipped = std::io::copy(&mut (&mut tar).take(padded), &mut std::io::sink())
            .map_err(|e| bad(format!("not a gzip'd tar: {e}")))?;
        if skipped != padded {
            return Err(bad("cut short"));
        }
    }
}

/// Reads one 512-byte block; `None` at a clean end.
fn read_block(r: &mut impl Read, block: &mut [u8; BLOCK]) -> Result<Option<()>, UpdateError> {
    let mut filled = 0;
    while filled < BLOCK {
        match r.read(&mut block[filled..]) {
            Ok(0) if filled == 0 => return Ok(None),
            Ok(0) => return Err(bad("cut short")),
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(bad(format!("not a gzip'd tar: {e}"))),
        }
    }
    Ok(Some(()))
}

/// The entry's path: ustar's `prefix/name`, NUL-terminated fields.
fn name(h: &[u8; BLOCK]) -> String {
    let field = |b: &[u8]| {
        let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
        String::from_utf8_lossy(&b[..end]).into_owned()
    };
    let name = field(&h[0..100]);
    let prefix = if &h[257..262] == b"ustar" {
        field(&h[345..500])
    } else {
        String::new()
    };
    let full = if prefix.is_empty() {
        name
    } else {
        format!("{prefix}/{name}")
    };
    full.trim_start_matches("./").to_owned()
}

fn octal(field: &[u8]) -> Option<u64> {
    let text: Vec<u8> = field
        .iter()
        .copied()
        .take_while(|&b| b != 0)
        .filter(|&b| b != b' ')
        .collect();
    if text.is_empty() || !text.iter().all(|b| (b'0'..=b'7').contains(b)) {
        return None;
    }
    u64::from_str_radix(std::str::from_utf8(&text).ok()?, 8).ok()
}

fn checksum_ok(h: &[u8; BLOCK]) -> bool {
    let sum: u64 = h
        .iter()
        .enumerate()
        .map(|(i, &b)| {
            if (148..156).contains(&i) {
                32
            } else {
                u64::from(b)
            }
        })
        .sum();
    octal(&h[148..156]) == Some(sum)
}

/// Test archives: a gzip'd ustar of `(path, bytes)` entries.
#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) fn pack(entries: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write;
    let mut tar = Vec::new();
    for (path, data) in entries {
        let mut h = [0u8; BLOCK];
        h[..path.len()].copy_from_slice(path.as_bytes());
        h[100..108].copy_from_slice(b"0000755\0");
        h[108..116].copy_from_slice(b"0000000\0");
        h[116..124].copy_from_slice(b"0000000\0");
        h[124..136].copy_from_slice(format!("{:011o}\0", data.len()).as_bytes());
        h[136..148].copy_from_slice(b"00000000000\0");
        h[156] = b'0';
        h[257..263].copy_from_slice(b"ustar\0");
        h[263..265].copy_from_slice(b"00");
        h[148..156].copy_from_slice(b"        ");
        let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
        h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        tar.extend_from_slice(&h);
        tar.extend_from_slice(data);
        tar.resize(tar.len().div_ceil(BLOCK) * BLOCK, 0);
    }
    tar.resize(tar.len() + 2 * BLOCK, 0);
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(&tar).unwrap();
    gz.finish().unwrap()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_binary_is_found_among_the_release_files() {
        let gz = pack(&[
            ("zaun-host-v0.9.0-x86_64-linux-musl/LICENSE", b"AGPL"),
            (
                "zaun-host-v0.9.0-x86_64-linux-musl/zaun-host",
                b"\x7fELF binary",
            ),
            ("zaun-host-v0.9.0-x86_64-linux-musl/README.md", b"readme"),
        ]);
        assert_eq!(binary(&gz).unwrap(), b"\x7fELF binary");
    }

    #[test]
    fn archives_without_it_or_broken_are_refused() {
        assert!(binary(&pack(&[("d/README.md", b"x")])).is_err());
        assert!(binary(&pack(&[("zaun-host", b"top level")])).is_err());
        assert!(binary(&pack(&[("a/b/zaun-host", b"too deep")])).is_err());
        assert!(binary(b"not gzip").is_err());
        let mut gz = pack(&[("d/zaun-host", &[7u8; 4000])]);
        gz.truncate(gz.len() / 2);
        assert!(binary(&gz).is_err(), "cut short");
    }

    #[test]
    fn a_tampered_header_is_refused() {
        use std::io::Write;
        let gz = pack(&[("d/zaun-host", b"bin")]);
        let mut tar = Vec::new();
        GzDecoder::new(&gz[..]).read_to_end(&mut tar).unwrap();
        tar[0] = b'e';
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        enc.write_all(&tar).unwrap();
        assert!(binary(&enc.finish().unwrap()).is_err());
    }
}
