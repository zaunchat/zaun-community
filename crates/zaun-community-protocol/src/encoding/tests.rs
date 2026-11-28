use proptest::prelude::*;

use super::*;

/// One field of every §3.1 type.
#[derive(Debug, Clone, PartialEq)]
struct Sample {
    a: u8,
    b: u16,
    c: u32,
    d: u64,
    e: bool,
    f: [u8; 2],
    g: Vec<u8>,
    h: String,
    i: Option<u16>,
    j: Option<u16>,
    k: Vec<u8>,
}

const MAX: usize = 16;

impl Encode for Sample {
    fn encode(&self, w: &mut Writer) -> Result<(), EncodeError> {
        w.u8(self.a);
        w.u16(self.b);
        w.u32(self.c);
        w.u64(self.d);
        w.bool(self.e);
        w.put(&self.f)?;
        w.bytes(&self.g, MAX)?;
        w.string(&self.h, MAX)?;
        w.option(self.i.as_ref(), Writer::put)?;
        w.option(self.j.as_ref(), Writer::put)?;
        w.list(&self.k, MAX, Writer::put)
    }
}

impl Decode for Sample {
    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            a: r.u8()?,
            b: r.u16()?,
            c: r.u32()?,
            d: r.u64()?,
            e: r.bool()?,
            f: r.get()?,
            g: r.bytes(MAX)?.to_vec(),
            h: r.string(MAX)?.to_owned(),
            i: r.option(Reader::get)?,
            j: r.option(Reader::get)?,
            k: r.list(MAX, Reader::get)?,
        })
    }
}

fn hex(text: &str) -> Vec<u8> {
    let text: String = text.split_whitespace().collect();
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

fn sample() -> Sample {
    Sample {
        a: 0x01,
        b: 0x0203,
        c: 5,
        d: 0x0102_0304_0506_0708,
        e: true,
        f: *b"ab",
        g: vec![0xff],
        h: "é".into(),
        i: None,
        j: Some(7),
        k: vec![9, 10],
    }
}

/// Written by hand from the §3.1 table, one line per field.
const SAMPLE_HEX: &str = "
    01                      # u8 1
    0203                    # u16 0x0203, big-endian
    00000005                # u32 5
    0102030405060708        # u64
    01                      # bool true
    6162                    # bytes[2] \"ab\", no prefix
    00000001 ff             # bytes: u32 length 1, then 0xff
    00000002 c3a9           # string \"é\": u32 byte length 2, UTF-8 C3 A9
    00                      # option none
    01 0007                 # option some(u16 7)
    00000002 09 0a          # list<u8>: u32 count 2, then 9 and 10
";

fn hand_hex() -> Vec<u8> {
    let stripped: String = SAMPLE_HEX
        .lines()
        .map(|line| line.split('#').next().unwrap_or(""))
        .collect();
    hex(&stripped)
}

#[test]
fn hand_derived_vector() {
    let expected = hand_hex();
    assert_eq!(to_bytes(&sample()).unwrap(), expected);
    assert_eq!(from_bytes::<Sample>(&expected).unwrap(), sample());
}

#[test]
fn malformed_inputs_are_rejected() {
    let good = hand_hex();
    for cut in 0..good.len() {
        assert!(from_bytes::<Sample>(&good[..cut]).is_err(), "cut {cut}");
    }
    let mut trailing = good.clone();
    trailing.push(0);
    assert_eq!(
        from_bytes::<Sample>(&trailing),
        Err(DecodeError::TrailingBytes(1))
    );
    let mut bad = good.clone();
    bad[15] = 2; // the bool
    assert_eq!(from_bytes::<Sample>(&bad), Err(DecodeError::InvalidBool(2)));
    let mut bad = good.clone();
    bad[29] = 2; // the first option tag
    assert_eq!(
        from_bytes::<Sample>(&bad),
        Err(DecodeError::InvalidOptionTag(2))
    );
    let mut bad = good.clone();
    bad[27..29].copy_from_slice(&[0xc3, 0x28]); // invalid UTF-8
    assert_eq!(from_bytes::<Sample>(&bad), Err(DecodeError::InvalidUtf8));
}

#[test]
fn lengths_are_checked_before_allocation() {
    // A u32::MAX length with an enormous limit fails on the remaining input, not on memory.
    let mut r = Reader::new(&[0xff, 0xff, 0xff, 0xff, 0x00]);
    assert_eq!(
        r.bytes(usize::MAX),
        Err(DecodeError::Truncated {
            needed: u32::MAX as usize,
            remaining: 1
        })
    );
    let mut r = Reader::new(&[0, 0, 0, 17]);
    assert_eq!(
        r.bytes(16),
        Err(DecodeError::OverLimit { len: 17, max: 16 })
    );
    let mut r = Reader::new(&[0xff, 0xff, 0xff, 0xff]);
    assert!(matches!(
        r.list(usize::MAX, Reader::u8),
        Err(DecodeError::Truncated { .. })
    ));
    let mut r = Reader::new(&[0, 0, 0, 3, 1, 2, 3]);
    assert_eq!(
        r.list(2, Reader::u8),
        Err(DecodeError::OverLimit { len: 3, max: 2 })
    );
    let mut w = Writer::new();
    assert_eq!(
        w.bytes(&[0; 17], 16),
        Err(EncodeError::OverLimit { len: 17, max: 16 })
    );
    assert_eq!(
        w.list(&[1u8, 2, 3], 2, Writer::put),
        Err(EncodeError::OverLimit { len: 3, max: 2 })
    );
}

fn arb_sample() -> impl Strategy<Value = Sample> {
    let bytes = || prop::collection::vec(any::<u8>(), 0..=MAX);
    (
        (
            any::<u8>(),
            any::<u16>(),
            any::<u32>(),
            any::<u64>(),
            any::<bool>(),
        ),
        (any::<[u8; 2]>(), bytes(), "\\PC{0,4}", any::<Option<u16>>()),
        (any::<Option<u16>>(), bytes()),
    )
        .prop_map(|((a, b, c, d, e), (f, g, h, i), (j, k))| Sample {
            a,
            b,
            c,
            d,
            e,
            f,
            g,
            h,
            i,
            j,
            k,
        })
}

proptest! {
    #[test]
    fn decode_after_encode_is_identity(s in arb_sample()) {
        let bytes = to_bytes(&s).unwrap();
        prop_assert_eq!(from_bytes::<Sample>(&bytes).unwrap(), s);
    }

    #[test]
    fn encode_after_decode_is_identity(s in arb_sample(), at in any::<prop::sample::Index>(), x in any::<u8>()) {
        // Valid input, and one-byte mutations of it: whatever decodes re-encodes identically.
        let mut bytes = to_bytes(&s).unwrap();
        prop_assert_eq!(to_bytes(&from_bytes::<Sample>(&bytes).unwrap()).unwrap(), bytes.clone());
        let i = at.index(bytes.len());
        bytes[i] = x;
        if let Ok(decoded) = from_bytes::<Sample>(&bytes) {
            prop_assert_eq!(to_bytes(&decoded).unwrap(), bytes);
        }
    }

    #[test]
    fn arbitrary_bytes_never_panic_and_round_trip_when_valid(bytes in prop::collection::vec(any::<u8>(), 0..64)) {
        if let Ok(decoded) = from_bytes::<Sample>(&bytes) {
            prop_assert_eq!(to_bytes(&decoded).unwrap(), bytes);
        }
    }
}
