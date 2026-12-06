//! Opus packet sizes and the Ogg page checksum.

/// The largest Opus packet kept: 120 ms of the largest frames (RFC 6716 §3.2.5 allows
/// 6 × 1275 bytes plus framing).
pub(crate) const PACKET_MAX: usize = 7_680;

/// Samples (at 48 kHz) one Opus packet holds, from its TOC byte; `None` for a malformed one.
pub fn packet_samples(packet: &[u8]) -> Option<u32> {
    let toc = *packet.first()?;
    let config = toc >> 3;
    let frame: u32 = match config {
        0..=11 => [480, 960, 1920, 2880][usize::from(config % 4)],
        12..=15 => [480, 960][usize::from(config % 2)],
        _ => [120, 240, 480, 960][usize::from(config % 4)],
    };
    let frames = match toc & 0b11 {
        0 => 1,
        1 | 2 => 2,
        _ => u32::from(*packet.get(1)? & 0x3f),
    };
    let samples = frame * frames;
    // At most 120 ms per packet.
    (frames > 0 && samples <= 5_760).then_some(samples)
}

/// Ogg's CRC-32 (polynomial 0x04c11db7, not reflected, initial value 0).
pub(crate) fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &b in bytes {
        crc ^= u32::from(b) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04c1_1db7
            } else {
                crc << 1
            };
        }
    }
    crc
}
