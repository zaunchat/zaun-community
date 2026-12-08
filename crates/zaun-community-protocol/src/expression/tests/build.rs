//! Minimal images built byte by byte: just the containers the header checks walk.

/// A PNG chunk (CRC not checked by the walk, so zero).
pub(super) fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&[0; 4]);
    out
}

/// A `width`×`height` PNG with `extra` chunks before its image data.
pub(super) fn png(width: u32, height: u32, extra: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut ihdr = width.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    out.extend(chunk(b"IHDR", &ihdr));
    for (kind, data) in extra {
        out.extend(chunk(kind, data));
    }
    out.extend(chunk(b"IDAT", &[1, 2, 3]));
    out.extend(chunk(b"IEND", &[]));
    out
}

/// A GIF89a of `frames` images, with `extensions` (label, first sub-block) before them.
pub(super) fn gif(width: u16, height: u16, frames: usize, extensions: &[(u8, &[u8])]) -> Vec<u8> {
    let mut out = b"GIF89a".to_vec();
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(&[0x80, 0, 0]); // a 2-colour global table
    out.extend_from_slice(&[0; 6]);
    for (label, data) in extensions {
        out.extend_from_slice(&[0x21, *label, data.len() as u8]);
        out.extend_from_slice(data);
        out.push(0);
    }
    for _ in 0..frames {
        out.extend_from_slice(&[0x21, 0xf9, 4, 0, 10, 0, 0, 0]);
        out.push(0x2c);
        out.extend_from_slice(&[0, 0, 0, 0]);
        out.extend_from_slice(&width.to_le_bytes());
        out.extend_from_slice(&height.to_le_bytes());
        out.extend_from_slice(&[0, 2, 2, 0x4c, 0x01, 0]);
    }
    out.push(0x3b);
    out
}

/// A WebP chunk, padded to an even length.
pub(super) fn riff_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = kind.to_vec();
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
    out
}

/// A WebP of `chunks`, with a RIFF size that matches.
pub(super) fn webp(chunks: &[Vec<u8>]) -> Vec<u8> {
    let body: Vec<u8> = chunks.concat();
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&((body.len() + 4) as u32).to_le_bytes());
    out.extend_from_slice(b"WEBP");
    out.extend(body);
    out
}

/// A lossless bitstream header of `width`×`height`.
pub(super) fn vp8l(width: u32, height: u32) -> Vec<u8> {
    let bits = (width - 1) | ((height - 1) << 14);
    let mut d = vec![0x2f];
    d.extend_from_slice(&bits.to_le_bytes());
    d.extend_from_slice(&[0, 0, 0]);
    riff_chunk(b"VP8L", &d)
}

/// An extended-format header: `flags` and a `width`×`height` canvas.
pub(super) fn vp8x(flags: u8, width: u32, height: u32) -> Vec<u8> {
    let mut d = vec![flags, 0, 0, 0];
    d.extend_from_slice(&(width - 1).to_le_bytes()[..3]);
    d.extend_from_slice(&(height - 1).to_le_bytes()[..3]);
    riff_chunk(b"VP8X", &d)
}

/// A JPEG segment: marker and payload, with its length.
pub(super) fn segment(marker: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0xff, marker];
    out.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

/// A one-component baseline JPEG of `width`×`height`, with `extra` segments after JFIF. Its
/// scan holds a stuffed `FF 00` and a restart marker, which the walk must step over.
pub(super) fn jpeg(width: u16, height: u16, extra: &[(u8, &[u8])]) -> Vec<u8> {
    let mut out = vec![0xff, 0xd8];
    out.extend(segment(0xe0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0"));
    for (marker, payload) in extra {
        out.extend(segment(*marker, payload));
    }
    out.extend(segment(0xdb, &[0; 65]));
    let mut sof = vec![8];
    sof.extend_from_slice(&height.to_be_bytes());
    sof.extend_from_slice(&width.to_be_bytes());
    sof.extend_from_slice(&[1, 1, 0x11, 0]);
    out.extend(segment(0xc0, &sof));
    out.extend(segment(0xc4, &[0; 17]));
    out.extend(segment(0xda, &[1, 1, 0, 0, 63, 0]));
    out.extend_from_slice(&[0x12, 0xff, 0x00, 0x34, 0xff, 0xd0, 0x56]);
    out.extend_from_slice(&[0xff, 0xd9]);
    out
}
